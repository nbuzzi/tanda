//! What changes: variables, places inside of them, and lists that grow.
//!
//! Before a block is changed it is made the own one of its variable, and the pointer to it is written back. From outside to inside, that
//! holds for each block on the way. A place in memory is kept as the block that it is in and how far inside, because an address may not
//! stay from one block of code to the next.
use crate::own::Held;
use crate::ssa::Var;
use crate::{Lower, Slot};
use std::mem::replace;
use tanda_core::ast::BinOp;
use tanda_core::hir::{self, Expr, ExprKind, Place};
use tanda_core::{Type, Value};
use tanda_ir::{Block, Cmp, End, IntOp, Kind, Mem, One, Op, To, Val, HEAD, ITEMS, LEN, ROOM};
use tanda_layout::{Call, Step, What};

/// Bytes from the beginning of a block: `index` times its size, and `more`
#[derive(Clone, Copy)]
struct Inside {
    block: Val,
    index: Option<(Val, u32)>,
    more: u32,
    /// The address, for the block of code in which it was made
    known: Option<(Block, Val)>,
}

/// Where one component is
#[derive(Clone, Copy)]
enum Cell {
    Var(Var),
    Mem(Mem, u32),
}

/// A place that can change, as far as compiled code finds it
pub struct Spot {
    /// None for a variable, whose components are `first` and those after it
    memory: Option<Inside>,
    first: Var,
    /// The layout around it, and which of its parts is the first one of the place
    layout: u32,
    part: usize,
    pub ty: u32,
    /// What is left of the path, which leads through Json
    rest: Vec<Step>,
    /// Position in the indexes of the path of the first one that is left
    indexes: usize,
}

impl Spot {
    /// Whether it is the whole path, so that compiled code can change the place.
    pub fn in_reach(&self) -> bool {
        self.rest.is_empty()
    }

    /// The indexes for the runtime
    pub fn left(&self, indexes: &[(u32, Vec<Val>)]) -> Vec<(u32, Vec<Val>)> {
        indexes[self.indexes..].to_vec()
    }

    /// The path for the runtime
    pub fn path(&self) -> Vec<Step> {
        self.rest.clone()
    }
}

/// One part of `a + b + c`
enum Joined {
    /// A list that is written there with a few items
    Items(Vec<Vec<Val>>),
    Value(Vec<Val>),
}

impl<'e> Lower<'e> {
    // Variables

    pub fn slot(&mut self, slot: u32) -> Slot {
        self.scope.slots.get(slot as usize).copied().flatten().unwrap_or_else(|| {
            self.broken::<()>("a variable without a value");
            Slot { ty: 0, first: 0 }
        })
    }

    /// A variable begins to live. `has` says that it takes the references in the value; otherwise somebody holds them as long as it lives,
    /// and it only reads.
    pub fn bind(&mut self, slot: u32, ty: &Type, vals: Vec<Val>, has: bool) {
        let ty = self.id(ty);
        self.bind_id(slot, ty, vals, has);
    }

    pub fn bind_id(&mut self, slot: u32, ty: u32, vals: Vec<Val>, has: bool) {
        let changes = self.scope.info.changed[slot as usize];
        if !has && changes {
            self.retain(&vals);
        }
        if !has && !changes {
            self.scope.info.keep(slot);
        }
        if vals.len() != self.tables.types.parts(ty).len() {
            self.broken::<()>("a value of another size");
        }
        let vars: Vec<Var> = vals.iter().map(|v| self.b.var(self.b.kind(*v))).collect();
        for (var, v) in vars.iter().zip(&vals) {
            self.b.set(*var, *v);
            if self.b.kind(*v) == Kind::Ptr && (has || changes) {
                // It keeps its value when nothing changes it and no read takes it.
                let stays = !changes && !self.scope.info.taken(slot);
                self.held.push(if stays { Held::Name(*v) } else { Held::Var(*var, changes) });
            }
        }
        self.scope.slots[slot as usize] = Some(Slot { ty, first: vars.first().copied().unwrap_or(0) });
    }

    /// Its value, which still belongs to it
    pub fn values(&mut self, slot: u32) -> Vec<Val> {
        let Slot { ty, first } = self.slot(slot);
        let n = self.tables.types.parts(ty).len() as Var;
        (first..first + n).map(|var| self.b.get(var)).collect()
    }

    pub fn copy(&mut self, slot: u32) -> Vec<Val> {
        let vals = self.values(slot);
        self.retain(&vals);
        vals
    }

    /// Its value, which it does not have after this
    pub fn take(&mut self, slot: u32) -> Vec<Val> {
        let vals = self.values(slot);
        let first = self.slot(slot).first;
        for (var, v) in (first..).zip(&vals) {
            if self.b.counts(*v) {
                self.empty(var);
            }
        }
        vals
    }

    /// The variable has nothing until it gets something.
    fn empty(&mut self, var: Var) {
        let null = self.b.zero(Kind::Ptr);
        self.b.set(var, null);
    }

    /// The value of a place that gets a new one before it is read again
    pub fn take_place(&mut self, place: &'e Place) -> Option<Vec<Val>> {
        let moves = self.scope.info.moves(place);
        if place.path.is_empty() {
            return Some(if moves { self.take(place.slot) } else { self.copy(place.slot) });
        }
        let mark = self.held.len();
        let span = replace(&mut self.span, place.span);
        let indexes = self.indexes(place, &[])?;
        let mut spot = self.walk(place, &indexes)?;
        if !spot.in_reach() {
            return self.broken("a method of a value in Json data");
        }
        let vals = self.spot_values(&mut spot);
        if moves {
            for (i, v) in vals.iter().enumerate() {
                if self.b.counts(*v) {
                    let null = self.b.zero(Kind::Ptr);
                    self.put(&mut spot, i, null);
                }
            }
        } else {
            self.retain(&vals);
        }
        self.span = span;
        self.give_back(mark);
        Some(vals)
    }

    // Assignments

    pub fn assign(&mut self, place: &'e Place, op: Option<BinOp>, value: &'e Expr) -> Option<()> {
        let mark = self.held.len();
        let joins = op == Some(BinOp::Add) && matches!(value.ty, Type::Str | Type::Bytes | Type::List(_));
        if place.path.is_empty() {
            let slot = self.slot(place.slot);
            if joins {
                let parts = chain(value);
                return self.append(slot.first, slot.ty, &parts, Some(place.slot));
            }
            let Some(op) = op else {
                // `x = x + a` is `x += a` when nothing changes `x` before.
                let parts = chain(value);
                if let (ExprKind::Local(first), true) = (&parts[0].kind, parts.len() > 1) {
                    if *first == place.slot && self.scope.info.stays(parts[0], *first, &parts[1..]) {
                        let span = replace(&mut self.span, value.span);
                        let done = self.append(slot.first, slot.ty, &parts[1..], Some(place.slot));
                        self.span = span;
                        return done;
                    }
                }
                let ty = self.type_of(slot.ty);
                let new = self.go_as(value, &ty)?;
                let old = self.values(place.slot);
                (slot.first..).zip(new).for_each(|(var, v)| self.b.set(var, v));
                self.release(&old);
                return Some(());
            };
            let b = self.scalar(value, &[])?;
            let a = self.values(place.slot)[0];
            let k = constant(value);
            let new = self.arithmetic(op, a, b, k)?;
            self.b.set(slot.first, new);
            return Some(());
        }
        // `x.y += a + b` has the parts `a` and `b`, like `x += a + b`.
        let parts = if joins { chain(value) } else { vec![value] };
        let indexes = self.indexes(place, &parts)?;
        let ready = self.held.len();
        let new = if parts.len() > 1 {
            let ty = self.id(&value.ty);
            if matches!(value.ty, Type::Str | Type::Bytes) {
                let pieces = self.pieces(&parts, Some(place.slot))?;
                vec![self.join(&pieces, 2)]
            } else {
                let room = self.b.int(0);
                let list = self.new_list(ty, room);
                let var = self.temp(list);
                self.append(var, ty, &parts, Some(place.slot))?;
                self.forget(ready);
                vec![self.b.get(var)]
            }
        } else {
            let new = self.go(value)?;
            if joins {
                self.hold(&new);
                self.count(&[(value, new[0])]);
            }
            new
        };
        // Alone in `held` since then, whatever it was made of
        self.waits(ready, &new);
        let span = replace(&mut self.span, place.span);
        let done = self.set(place, &indexes, op, value, &new, mark);
        self.span = span;
        done?;
        self.give_back(mark);
        Some(())
    }

    /// Puts a value, or what `op` makes of the old one and it, in a place that is inside of a variable. It takes the value from `held`.
    fn set(
        &mut self,
        place: &'e Place,
        indexes: &[(u32, Vec<Val>)],
        op: Option<BinOp>,
        value: &'e Expr,
        new: &[Val],
        mark: usize,
    ) -> Option<()> {
        let mut spot = self.walk_on(place, indexes, op.is_none())?;
        if !spot.rest.is_empty() {
            let what = What::Set(spot.path(), op);
            let mut args = spot.left(indexes);
            args.push((self.id(&value.ty), new.to_vec()));
            let unit = self.id(&Type::Unit);
            self.change(&mut spot, what, &args, unit);
            return Some(());
        }
        match (op, &value.ty) {
            // The place has nothing meanwhile, so what grows there is not copied.
            (Some(BinOp::Add), Type::Str | Type::Bytes | Type::List(_)) => self.extend(&mut spot, new[0]),
            (Some(op), _) => {
                let old = self.spot_values(&mut spot)[0];
                let v = self.arithmetic(op, old, new[0], None)?;
                self.put(&mut spot, 0, v);
            }
            (None, _) => {
                let old = self.spot_values(&mut spot);
                for (i, v) in new.iter().enumerate() {
                    self.put(&mut spot, i, *v);
                }
                self.given(mark, new);
                self.release(&old);
            }
        }
        Some(())
    }

    /// The values of the indexes of a path, with their types. They wait in `held` as far as they have to.
    pub fn indexes(&mut self, place: &'e Place, later: &[&'e Expr]) -> Option<Vec<(u32, Vec<Val>)>> {
        let mut exprs: Vec<&'e Expr> = vec![];
        for step in &place.path {
            if let hir::Step::Index(e) = step {
                exprs.push(e);
            }
        }
        let n = exprs.len();
        exprs.extend(later);
        let mut out = vec![];
        for i in 0..n {
            let vals = self.look(exprs[i], &exprs[i + 1..], Some(place.slot))?;
            out.push((self.id(&exprs[i].ty), vals));
        }
        Some(out)
    }

    // Places

    /// Goes along a path as far as records, lists and maps reach, and makes each block on the way the own one of the variable. The steps
    /// inside of Json data are left for the runtime.
    pub fn walk(&mut self, place: &'e Place, indexes: &[(u32, Vec<Val>)]) -> Option<Spot> {
        self.walk_on(place, indexes, false)
    }

    /// With `new` the key at the end of the path may be missing. Its value has only zeros then, until who asks puts one there.
    fn walk_on(&mut self, place: &'e Place, indexes: &[(u32, Vec<Val>)], new: bool) -> Option<Spot> {
        let slot = self.slot(place.slot);
        let mut spot = Spot { memory: None, first: slot.first, layout: 0, part: 0, ty: slot.ty, rest: vec![], indexes: 0 };
        for (i, step) in place.path.iter().enumerate() {
            match (step, self.type_of(spot.ty)) {
                (hir::Step::Field(field), _) => {
                    let (from, _, ty) = self.field(spot.ty, *field as usize);
                    if let Some(layout) = self.boxed(spot.ty) {
                        let block = self.own(&mut spot, "block_own");
                        spot.memory = Some(Inside { block, index: None, more: HEAD, known: None });
                        (spot.layout, spot.part) = (layout, 0);
                    }
                    spot.first += from as Var;
                    spot.part += from;
                    spot.ty = ty;
                }
                (hir::Step::Index(_), Type::List(item)) => {
                    let at = indexes[spot.indexes].1[0];
                    // Whether it is there does not depend on whose list it is.
                    let list = self.spot_values(&mut spot)[0];
                    let at = self.position(list, at);
                    let list = self.own(&mut spot, "list_own");
                    let block = self.block_of(spot.ty);
                    let layout = self.block_layout(block);
                    let size = self.tables.types.layouts[layout as usize].size;
                    spot.memory = Some(Inside { block: list, index: Some((at, size)), more: ITEMS, known: None });
                    (spot.layout, spot.part, spot.ty) = (layout, 0, self.id(&item));
                    spot.indexes += 1;
                }
                (hir::Step::Index(_), Type::Map(_, value)) => {
                    let key = &indexes[spot.indexes].1;
                    let map = self.own(&mut spot, "block_own");
                    let last = i + 1 == place.path.len();
                    let at = if new && last { self.new_key(spot.ty, map, key, i64::MAX) } else { self.at_key(spot.ty, map, key) };
                    spot.memory = Some(Inside { block: at, index: None, more: 0, known: None });
                    (spot.layout, spot.part, spot.ty) = (self.halves(spot.ty).1, 0, self.id(&value));
                    spot.indexes += 1;
                }
                _ => {
                    let rest = place.path[i..].iter().map(|step| match step {
                        hir::Step::Field(i) => Step::Field(*i),
                        hir::Step::Index(_) => Step::Index,
                    });
                    spot.rest = rest.collect();
                    return Some(spot);
                }
            }
        }
        Some(spot)
    }

    /// One component of the place
    fn cell(&self, spot: &Spot, i: usize) -> Cell {
        if spot.memory.is_none() {
            return Cell::Var(spot.first + i as Var);
        }
        let part = self.tables.types.layouts[spot.layout as usize].parts[spot.part + i];
        Cell::Mem(part.mem, part.at)
    }

    /// From where a place in memory is counted, for this block of code
    fn address(&mut self, spot: &mut Spot) -> (Val, u32) {
        let Some(inside) = &mut spot.memory else { return (0, 0) };
        let Some((index, size)) = inside.index else { return (inside.block, inside.more) };
        let here = self.b.here();
        match inside.known {
            Some((block, v)) if block == here => (v, 0),
            _ => {
                let op = Op::Item { base: inside.block, index, size, more: inside.more as i32 };
                let v = self.b.one(op, Kind::Addr);
                inside.known = Some((here, v));
                (v, 0)
            }
        }
    }

    pub fn spot_values(&mut self, spot: &mut Spot) -> Vec<Val> {
        let n = self.tables.types.parts(spot.ty).len();
        (0..n).map(|i| self.read(spot, i)).collect()
    }

    fn read(&mut self, spot: &mut Spot, i: usize) -> Val {
        match self.cell(spot, i) {
            Cell::Var(var) => self.b.get(var),
            Cell::Mem(mem, at) => {
                let (from, more) = self.address(spot);
                self.b.load(mem, from, more + at)
            }
        }
    }

    fn put(&mut self, spot: &mut Spot, i: usize, v: Val) {
        match self.cell(spot, i) {
            Cell::Var(var) => self.b.set(var, v),
            Cell::Mem(mem, at) => {
                let (to, more) = self.address(spot);
                self.b.store(mem, to, more + at, v);
            }
        }
    }

    /// The block in this place, after `rare` made it fit when `good` does not hold. That runs on the side, and has to put the new one in
    /// the place when it is in memory.
    fn block_in(&mut self, spot: &mut Spot, old: Val, good: Val, rare: impl FnOnce(&mut Self, &mut Spot) -> Val) -> Val {
        let (bad, next) = (self.b.cold(), self.b.next());
        self.b.param(next, Kind::Ptr);
        self.b.end(End::Branch(good, To { block: next, args: vec![old] }, To { block: bad, args: vec![] }));
        self.b.go_to(bad);
        let new = rare(self, spot);
        if spot.memory.is_some() {
            self.put(spot, 0, new);
        }
        self.b.jump(next, vec![new]);
        self.b.go_to(next);
        let new = self.b.params(next)[0];
        if spot.memory.is_none() {
            self.put(spot, 0, new);
        }
        new
    }

    /// The block that the place has, which nobody else has after this.
    pub fn own(&mut self, spot: &mut Spot, how: &str) -> Val {
        let old = self.read(spot, 0);
        let alone = self.alone(old);
        self.block_in(spot, old, alone, |me, _| me.rt(how, vec![old], &[])[0])
    }

    /// Whether a block has one reference.
    fn alone(&mut self, block: Val) -> Val {
        let count = self.b.load(Mem::Int, block, 0);
        let one = self.b.int(1);
        self.b.cmp(Cmp::Eq, count, one)
    }

    /// Calls the runtime for a change of what is in this place, which has one component. Gives the result.
    pub fn change(&mut self, spot: &mut Spot, what: What, args: &[(u32, Vec<Val>)], result: u32) -> Vec<Val> {
        let types = args.iter().map(|(id, _)| *id).collect();
        self.tables.calls.push(Call { what, args: types, place: Some(spot.ty), result });
        let old = self.read(spot, 0);
        let null = self.b.zero(Kind::Ptr);
        self.put(spot, 0, null);
        let mut all = vec![self.b.int(self.tables.calls.len() as i64 - 1), self.site(), self.b.int(1), old];
        for (_, vals) in args {
            all.extend(self.words(vals));
        }
        let mut fixed = vec![];
        let out = self.result_of(result, |me, kinds| {
            let out = me.rt("change", all, &[&[Kind::Ptr], kinds].concat());
            fixed = out[..2].to_vec();
            out
        });
        self.put(spot, 0, fixed[1]);
        self.ok(fixed[0]);
        out
    }

    // Lists

    pub fn new_list(&mut self, id: u32, room: Val) -> Val {
        let block = self.block_of(id);
        let block = self.b.int(block as i64);
        self.rt("list_new", vec![block, room], &[])[0]
    }

    /// The numbers of a range as a list. That costs its weight, or nothing.
    pub fn range_list(&mut self, ends: &[Val], costs: bool) -> Val {
        let id = self.id(&Type::List(Box::new(Type::Int)));
        let block = self.block_of(id);
        let args = vec![self.b.int(block as i64), ends[0], ends[1], self.site(), self.b.int(costs as i64)];
        let out = self.rt("list_range", args, &[]);
        self.ok(out[0]);
        out[1]
    }

    /// The position in a list, where a negative one counts from the end. Fails when it is not there.
    pub fn position(&mut self, list: Val, at: Val) -> Val {
        let len = self.b.load(Mem::Int, list, LEN);
        let good = self.b.cmp(Cmp::Ult, at, len);
        let (other, next) = (self.b.cold(), self.b.next());
        self.b.param(next, Kind::Int);
        self.b.end(End::Branch(good, To { block: next, args: vec![at] }, To { block: other, args: vec![] }));
        self.b.go_to(other);
        // Without a sign, one past the end only gets larger, and one before the beginning stays large.
        let back = self.b.one(Op::Bin(IntOp::Add, at, len), Kind::Int);
        let good = self.b.cmp(Cmp::Ult, back, len);
        let bad = self.b.one(Op::One(One::Not, good), Kind::Bool);
        self.fail_when(bad, |me| {
            let site = me.site();
            me.fail("fail_index", vec![at, len, site]);
        });
        self.b.jump(next, vec![back]);
        self.b.go_to(next);
        self.b.params(next)[0]
    }

    /// The components of the item at a position that is there. They still belong to the list.
    pub fn item(&mut self, id: u32, list: Val, at: Val) -> Vec<Val> {
        let block = self.block_of(id);
        let layout = self.block_layout(block);
        let from = self.item_at(layout, list, at);
        (0..self.tables.types.layouts[layout as usize].parts.len()).map(|i| self.load_part(layout, i, from, 0)).collect()
    }

    fn item_at(&mut self, layout: u32, list: Val, at: Val) -> Val {
        let size = self.tables.types.layouts[layout as usize].size;
        self.b.one(Op::Item { base: list, index: at, size, more: ITEMS as i32 }, Kind::Addr)
    }

    /// Writes an item where the list has room. The length stays.
    pub fn put_item(&mut self, id: u32, list: Val, at: Val, vals: &[Val]) {
        let block = self.block_of(id);
        let layout = self.block_layout(block);
        let to = self.item_at(layout, list, at);
        for (i, v) in vals.iter().enumerate() {
            self.store_part(layout, i, to, 0, *v);
        }
    }

    /// A value that others wait for while it changes. It is given back like them.
    pub fn temp(&mut self, v: Val) -> Var {
        let var = self.b.var(self.b.kind(v));
        self.b.set(var, v);
        self.held.push(Held::Temp(var));
        var
    }

    /// A variable with one component of this type
    pub fn var_spot(var: Var, ty: u32) -> Spot {
        Spot { memory: None, first: var, layout: 0, part: 0, ty, rest: vec![], indexes: 0 }
    }

    /// Adds an item to the list in this place, and takes it.
    pub fn push(&mut self, spot: &mut Spot, vals: &[Val]) {
        let old = self.read(spot, 0);
        let len = self.b.load(Mem::Int, old, LEN);
        let room = self.b.load(Mem::Int, old, ROOM);
        let more = self.b.cmp(Cmp::Lt, len, room);
        let alone = self.alone(old);
        let no = self.b.bool(false);
        let good = self.b.one(Op::Select(more, alone, no), Kind::Bool);
        let mark = self.held.len();
        self.hold(vals);
        let list = self.block_in(spot, old, good, |me, spot| {
            let one = me.b.int(1);
            me.make_room(spot, old, one)
        });
        self.forget(mark);
        let id = spot.ty;
        self.put_item(id, list, len, vals);
        let one = self.b.int(1);
        let len = self.b.one(Op::Bin(IntOp::Add, len, one), Kind::Int);
        self.b.store(Mem::Int, list, LEN, len);
    }

    /// Takes the last item out of the list in this place.
    pub fn pop(&mut self, spot: &mut Spot, ty: &Type) -> Option<Vec<Val>> {
        let out = self.id(ty);
        let list = self.own(spot, "list_own");
        let len = self.b.load(Mem::Int, list, LEN);
        let zero = self.b.int(0);
        let empty = self.b.cmp(Cmp::Eq, len, zero);
        let (none, some) = (self.b.next(), self.b.next());
        self.b.branch(empty, none, some);
        let mut end = None;
        self.b.go_to(some);
        let one = self.b.int(1);
        let last = self.b.one(Op::Bin(IntOp::Sub, len, one), Kind::Int);
        let item = self.item(spot.ty, list, last);
        self.b.store(Mem::Int, list, LEN, last);
        let some = self.variant(out, 1, item);
        self.meet(&mut end, some);
        self.b.go_to(none);
        let none = self.variant(out, 0, vec![]);
        self.meet(&mut end, none);
        self.met(end)
    }

    /// A list that nobody else has, with room for more items. The place has nothing meanwhile, because the runtime takes the list.
    fn make_room(&mut self, spot: &mut Spot, old: Val, more: Val) -> Val {
        let null = self.b.zero(Kind::Ptr);
        self.put(spot, 0, null);
        let site = self.site();
        let out = self.rt("list_room", vec![old, more, site], &[]);
        self.ok(out[0]);
        out[1]
    }

    /// Adds a text or list at the end of the one in this place. Costs nothing. The other one stays as it is.
    pub fn extend(&mut self, spot: &mut Spot, other: Val) {
        let old = self.read(spot, 0);
        let null = self.b.zero(Kind::Ptr);
        self.put(spot, 0, null);
        let name = if matches!(self.type_of(spot.ty), Type::Str | Type::Bytes) { "text_add" } else { "list_extend" };
        let site = self.site();
        let out = self.rt(name, vec![old, other, site], &[]);
        self.ok(out[0]);
        self.put(spot, 0, out[1]);
    }

    // Texts and lists that are joined

    /// Adds parts at the end of the text or list in a variable, after all of them have run. Each one costs its weight.
    pub fn append(&mut self, var: Var, id: u32, parts: &[&'e Expr], avoid: Option<u32>) -> Option<()> {
        if matches!(self.type_of(id), Type::Str | Type::Bytes) {
            if let Some(done) = self.append_text(Slot { ty: id, first: var }, parts, avoid) {
                return done;
            }
        }
        let mark = self.held.len();
        let mut ready = vec![];
        for (i, part) in parts.iter().enumerate() {
            match (&part.kind, &part.ty) {
                (ExprKind::List(items), Type::List(ty)) if items.len() <= 8 => {
                    let mut all = vec![];
                    for item in items {
                        let vals = self.go_as(item, ty)?;
                        self.hold(&vals);
                        all.push(vals);
                    }
                    ready.push(Joined::Items(all));
                }
                _ => ready.push(Joined::Value(self.look(part, &parts[i + 1..], avoid)?)),
            }
        }
        let weighs = parts.iter().zip(&ready).filter_map(|(e, part)| match part {
            Joined::Items(_) => None,
            Joined::Value(vals) => Some((*e, vals[0])),
        });
        self.count(&weighs.collect::<Vec<_>>());
        let mut spot = Self::var_spot(var, id);
        for part in ready {
            match part {
                Joined::Items(items) => {
                    for vals in items {
                        self.given(mark, &vals);
                        self.push(&mut spot, &vals);
                    }
                }
                Joined::Value(vals) => self.extend(&mut spot, vals[0]),
            }
        }
        self.give_back(mark);
        Some(())
    }

    /// Counts the weight of these texts or lists.
    fn count(&mut self, parts: &[(&Expr, Val)]) {
        let mut all = None;
        for (e, v) in parts {
            // Most constants weigh nothing.
            if matches!(&e.kind, ExprKind::Const(Value::Str(text)) if text.len() < 1024) {
                continue;
            }
            let weight = self.weight(&e.ty, *v);
            all = Some(match all {
                Some(before) => self.b.one(Op::Bin(IntOp::Add, before, weight), Kind::Int),
                None => weight,
            });
        }
        if let Some(all) = all {
            self.steps_by(all);
        }
    }

    /// `a + b + c` of texts or lists
    pub fn joined(&mut self, e: &'e Expr) -> Option<Vec<Val>> {
        let parts = chain(e);
        let id = self.id(&e.ty);
        let grows = matches!(parts[0].kind, ExprKind::Local(slot) if self.scope.info.takes(parts[0], slot));
        let mark = self.held.len();
        if matches!(e.ty, Type::Str | Type::Bytes) && !grows {
            let pieces = self.pieces(&parts, None)?;
            let out = self.join(&pieces, 0);
            self.give_back(mark);
            return Some(vec![out]);
        }
        let first = self.go(parts[0])?[0];
        let var = self.temp(first);
        self.append(var, id, &parts[1..], None)?;
        let out = self.b.get(var);
        self.forget(mark);
        Some(vec![out])
    }

    /// The weight of a text or list
    pub fn weight(&mut self, ty: &Type, v: Val) -> Val {
        let len = self.b.load(Mem::Int, v, LEN);
        let by = self.b.int(if matches!(ty, Type::List(_)) { 5 } else { 10 });
        self.b.one(Op::Bin(IntOp::Shr, len, by), Kind::Int)
    }
}

/// `a + b + c` of texts or lists as its parts, in order. Anything else is one part.
fn chain(e: &Expr) -> Vec<&Expr> {
    let mut parts = vec![];
    let mut todo = vec![e];
    while let Some(e) = todo.pop() {
        match &e.kind {
            ExprKind::Binary(BinOp::Add, a, b) if matches!(e.ty, Type::Str | Type::Bytes | Type::List(_)) => todo.extend([&**b, &**a]),
            _ => parts.push(e),
        }
    }
    parts
}

/// The number, when it is written there
pub fn constant(e: &Expr) -> Option<i64> {
    match e.kind {
        ExprKind::Const(Value::Int(i)) if e.ty == Type::Int => Some(i),
        _ => None,
    }
}
