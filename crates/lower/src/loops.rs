//! Loops, and builtins that are given a function. Those are loops too, written out here. A lambda that is written as the argument is the
//! body, and anything else is called.
use crate::expr::Callee;
use crate::info::Info;
use crate::ssa::Var;
use crate::{Around, Exit, Lower, Scope};
use std::mem::replace;
use tanda_core::hir::{Expr, ExprKind, Lambda, Pat};
use tanda_core::Type;
use tanda_ir::{Block, Cmp, IntOp, Kind, Mem, Op, Val, LEN};
use tanda_layout::{Call, How, What};

/// What a loop goes over
enum Over {
    /// Up to this number
    Ints(Val),
    /// Its type, the list and its length
    Items(u32, Val, Val),
    /// The call of the runtime, the map, and the type of a pair
    Pairs(i64, Val, u32),
    Chars(Val),
}

/// One turn. The code after `turn` is the body.
struct Turn {
    /// Where the next turn begins
    top: Block,
    /// Where the loop ends when there are no more
    out: Block,
    ty: u32,
    item: Vec<Val>,
    /// The item is a value of its own, which waits since `base`. Otherwise it belongs to the list.
    own: bool,
    base: usize,
    /// How many came before
    at: Val,
}

/// A function given to a builtin
enum Given<'e> {
    Here(&'e Lambda),
    Func(u32),
    Value(Val),
}

/// An argument: its type, its value, and whether the function gets the references in it
type Arg = (u32, Vec<Val>, bool);

impl<'e> Lower<'e> {
    // Turns

    /// Runs what a loop goes over, and gives it with the variable that counts. With `lazy` a range does not become a list. Otherwise it
    /// does, and that costs nothing either.
    fn over(&mut self, list: &'e Expr, lazy: bool, later: &[&'e Expr]) -> Option<(Over, Var)> {
        let list = if let ExprKind::RangeToList(range) = &list.kind { range } else { list };
        let at = self.b.var(Kind::Int);
        if list.ty == Type::Range {
            let ends = match &list.kind {
                ExprKind::Range { from, to, inclusive } if lazy => {
                    let from = self.scalar(from, &[to])?;
                    let to = self.scalar(to, &[])?;
                    vec![from, if *inclusive { self.plus_one(to) } else { to }]
                }
                _ => self.look(list, &[], None)?,
            };
            if lazy {
                self.b.set(at, ends[0]);
                return Some((Over::Ints(ends[1]), at));
            }
            let span = replace(&mut self.span, list.span);
            let items = self.range_list(&ends, false);
            self.span = span;
            self.hold(&[items]);
            let id = self.id(&Type::List(Box::new(Type::Int)));
            return Some((self.items(id, items, at), at));
        }
        let vals = self.look(list, later, None)?;
        let over = match &list.ty {
            Type::Map(k, v) => {
                let pair = self.id(&Type::Tuple(vec![(**k).clone(), (**v).clone()]));
                let map = self.id(&list.ty);
                self.tables.calls.push(Call { what: What::NextPair, args: vec![map], place: None, result: pair });
                let zero = self.b.int(0);
                self.b.set(at, zero);
                Over::Pairs(self.tables.calls.len() as i64 - 1, vals[0], pair)
            }
            Type::Str => {
                let zero = self.b.int(0);
                self.b.set(at, zero);
                Over::Chars(vals[0])
            }
            Type::Json => {
                let (json, id) = (self.id(&Type::Json), self.id(&Type::List(Box::new(Type::Json))));
                let items = self.call(What::JsonItems, &[(json, vals)], id);
                self.hold(&items);
                self.items(id, items[0], at)
            }
            Type::List(_) => {
                let id = self.id(&list.ty);
                self.items(id, vals[0], at)
            }
            _ => return self.broken("a loop over something that has no items"),
        };
        Some((over, at))
    }

    fn items(&mut self, id: u32, list: Val, at: Var) -> Over {
        let zero = self.b.int(0);
        self.b.set(at, zero);
        Over::Items(id, list, self.b.load(Mem::Int, list, LEN))
    }

    /// Begins a turn, which is counted when there is a next item.
    fn turn(&mut self, over: &Over, count: Var) -> Turn {
        let (top, inside, out) = (self.b.block(), self.b.block(), self.b.block());
        let base = self.held.len();
        self.b.jump(top, vec![]);
        self.b.go_to(top);
        let at = self.b.get(count);
        let mut next = None;
        let (more, ty, mut item) = match over {
            Over::Ints(end) => (self.b.cmp(Cmp::Lt, at, *end), self.id(&Type::Int), vec![at]),
            Over::Items(id, _, len) => {
                let Type::List(item) = self.type_of(*id) else { unreachable!("a list") };
                (self.b.cmp(Cmp::Lt, at, *len), self.id(&item), vec![])
            }
            Over::Pairs(call, map, pair) => {
                let args = vec![self.b.int(*call), *map, at];
                let mut more = 0;
                let vals = self.result_of(*pair, |me, kinds| {
                    let out = me.rt("next_pair", args, kinds);
                    more = out[0];
                    out
                });
                (more, *pair, vals)
            }
            Over::Chars(text) => {
                let found = self.rt("next_char", vec![*text, at], &[]);
                next = Some(found[1]);
                let null = self.b.zero(Kind::Ptr);
                (self.b.cmp(Cmp::Ne, found[0], null), self.id(&Type::Str), vec![found[0]])
            }
        };
        let own = matches!(over, Over::Pairs(..) | Over::Chars(_));
        self.b.branch(more, inside, out);
        self.enter(inside);
        if own {
            self.hold(&item);
        }
        self.step();
        if let Over::Items(id, list, _) = over {
            item = self.item(*id, *list, at);
        }
        let next = next.unwrap_or_else(|| self.add(at, 1));
        self.b.set(count, next);
        Turn { top, out, ty, item, own, base, at }
    }

    /// The end of the loop: no more turns begin, and the code goes on after the last one.
    fn done(&mut self, turn: &Turn) {
        self.held.truncate(turn.base);
        self.b.seal(turn.top);
        self.enter(turn.out);
    }

    fn add(&mut self, a: Val, n: i64) -> Val {
        let n = self.b.int(n);
        self.b.one(Op::Bin(IntOp::Add, a, n), Kind::Int)
    }

    pub fn for_(&mut self, pat: &'e Pat, list: &'e Expr, body: &'e Expr) -> Option<Vec<Val>> {
        let mark = self.held.len();
        let (over, count) = self.over(list, true, &[body])?;
        let turn = self.turn(&over, count);
        self.scope.loops.push(Around { base: turn.base, again: turn.top, out: turn.out });
        let names = self.fits(pat, turn.ty, &turn.item);
        if turn.own {
            self.give_names(names, turn.base);
        } else {
            // The list stays as it is meanwhile, so its items can be read there.
            names.into_iter().for_each(|(slot, ty, vals)| self.bind_id(slot, ty, vals, false));
        }
        if let Some(vals) = self.go(body) {
            self.release(&vals);
            self.give_back(turn.base);
            self.b.jump(turn.top, vec![]);
        }
        self.scope.loops.pop();
        self.done(&turn);
        self.give_back(mark);
        Some(vec![])
    }

    // Functions that were given

    fn given_function(&mut self, f: &'e Expr) -> Option<Given<'e>> {
        Some(match &f.kind {
            ExprKind::Lambda(lambda) => Given::Here(lambda),
            ExprKind::FuncRef(index) => Given::Func(self.func(*index)),
            _ => Given::Value(self.look(f, &[], None)?[0]),
        })
    }

    /// The value of the function for these arguments. None when it never gives one.
    fn apply(&mut self, f: &Given<'e>, args: Vec<Arg>, result: &'e Type) -> Option<Vec<Val>> {
        let callee = match f {
            Given::Here(lambda) => return self.inline(lambda, args, result),
            Given::Func(id) => Callee::Func(*id),
            Given::Value(block) => Callee::Value(*block),
        };
        let mut all = vec![];
        for (_, vals, has) in args {
            if !has {
                self.retain(&vals);
            }
            all.extend(vals);
        }
        Some(self.invoke(callee, all, result))
    }

    /// Runs the body of a lambda here. What it captures cannot change while it runs, so it reads the variables.
    fn inline(&mut self, lambda: &'e Lambda, args: Vec<Arg>, result: &'e Type) -> Option<Vec<Val>> {
        let mut slots = vec![None; lambda.slots as usize];
        for (slot, captured) in slots[lambda.params as usize..].iter_mut().zip(&lambda.captures) {
            *slot = Some(self.slot(*captured));
        }
        let base = self.held.len();
        let exit = Exit { block: None, base, ty: Some(result) };
        let outer = replace(&mut self.scope, Scope { slots, info: Info::of_lambda(lambda), exit, loops: vec![] });
        for (slot, (ty, vals, has)) in (0..).zip(args) {
            self.bind_id(slot, ty, vals, has);
        }
        let value = self.go_as(&lambda.body, result);
        let value = self.exits(value);
        if value.is_some() {
            self.give_back(base);
        }
        self.held.truncate(base);
        self.scope = outer;
        value
    }

    // Builtins that are given a function

    pub fn machine(&mut self, name: &str, args: &'e [Expr], ty: &'e Type) -> Option<Vec<Val>> {
        let mark = self.held.len();
        let out = match (name, args) {
            ("print", [value]) => {
                let vals = self.look(value, &[], None)?;
                let id = self.id(&value.ty);
                let mut all = vec![self.b.int(id as i64), self.site()];
                all.extend(self.words(&vals));
                let status = self.rt("print", all, &[])[0];
                self.ok(status);
                vec![]
            }
            ("fail", [msg]) => {
                let msg = self.look(msg, &[], None)?[0];
                let site = self.site();
                self.fail("fail_text", vec![msg, site]);
                return None;
            }
            (_, [first, .., f]) => {
                let Type::Fn(_, result) = &f.ty else { return self.broken("a builtin without its function") };
                match name {
                    "list.map" | "list.filter" | "list.filter_map" | "list.flat_map" | "list.par_map" => {
                        self.make_list(name, first, f, result, ty)?
                    }
                    "list.each" => {
                        let (over, count) = self.over(first, true, &[f])?;
                        let f = self.given_function(f)?;
                        let turn = self.turn(&over, count);
                        if let Some(vals) = self.apply(&f, vec![(turn.ty, turn.item.clone(), false)], result) {
                            self.release(&vals);
                            self.b.jump(turn.top, vec![]);
                        }
                        self.done(&turn);
                        vec![]
                    }
                    "list.fold" => self.fold(first, &args[1], f, ty)?,
                    "list.any" | "list.all" | "list.count" => self.ask(name, first, f, result)?,
                    "list.find" | "list.position" => self.find(name, first, f, result, ty)?,
                    "list.sort_by" => self.combine(How::Sort, first, f, result, ty)?,
                    "list.min_by" => self.combine(How::Min, first, f, result, ty)?,
                    "list.max_by" => self.combine(How::Max, first, f, result, ty)?,
                    "list.group_by" => self.combine(How::Group, first, f, result, ty)?,
                    "list.partition" => self.combine(How::Partition, first, f, result, ty)?,
                    "option.map" | "option.and_then" | "result.map" => self.map_inside(name, first, f, result, ty)?,
                    _ => return self.broken(&format!("the builtin {name} is not known here")),
                }
            }
            _ => return self.broken(&format!("the builtin {name} cannot be called like this")),
        };
        self.give_back(mark);
        Some(out)
    }

    fn make_list(&mut self, name: &str, list: &'e Expr, f: &'e Expr, result: &'e Type, ty: &'e Type) -> Option<Vec<Val>> {
        let (over, count, f) = if name == "list.par_map" {
            // Its items are there before the first call, and a lambda is called like any other function.
            let range = if let ExprKind::RangeToList(range) = &list.kind { range } else { list };
            let vals = self.look(range, &[f], None)?;
            let (id, items) = if range.ty == Type::Range {
                let items = self.range_list(&vals, false);
                self.hold(&[items]);
                (self.id(&Type::List(Box::new(Type::Int))), items)
            } else {
                (self.id(&range.ty), vals[0])
            };
            let f = match &f.kind {
                ExprKind::Lambda(_) => Given::Value(self.look(f, &[], None)?[0]),
                _ => self.given_function(f)?,
            };
            let count = self.b.var(Kind::Int);
            (self.items(id, items, count), count, f)
        } else {
            let (over, count) = self.over(list, true, &[f])?;
            (over, count, self.given_function(f)?)
        };
        let id = self.id(ty);
        // It grows as in the interpreter, even when it is known how long it gets: only the runtime knows how long it may get.
        let room = self.b.int(0);
        let new = self.new_list(id, room);
        let before = self.held.len();
        let out = self.temp(new);
        let mut spot = Self::var_spot(out, id);
        let turn = self.turn(&over, count);
        if let Some(vals) = self.apply(&f, vec![(turn.ty, turn.item.clone(), false)], result) {
            match name {
                "list.filter" => {
                    let keep = self.b.block();
                    self.b.branch(vals[0], keep, turn.top);
                    self.enter(keep);
                    self.retain(&turn.item);
                    self.push(&mut spot, &turn.item);
                }
                "list.filter_map" => {
                    let option = self.id(result);
                    let some = self.is_variant(option, &vals, 1);
                    let (keep, not) = (self.b.block(), self.b.block());
                    self.b.branch(some, keep, not);
                    self.enter(not);
                    self.release(&vals);
                    self.b.jump(turn.top, vec![]);
                    self.enter(keep);
                    self.hold(&vals);
                    let (_, inside) = self.payload(option, &vals, 1, 0);
                    self.take_out(turn.base, &inside);
                    self.push(&mut spot, &inside);
                }
                "list.flat_map" => {
                    self.hold(&vals);
                    let n = self.weight(result, vals[0]);
                    self.steps_by(n);
                    self.extend(&mut spot, vals[0]);
                    self.give_back(turn.base);
                }
                _ => self.push(&mut spot, &vals),
            }
            self.b.jump(turn.top, vec![]);
        }
        self.done(&turn);
        let new = self.b.get(out);
        self.forget(before);
        Some(vec![new])
    }

    fn fold(&mut self, list: &'e Expr, init: &'e Expr, f: &'e Expr, ty: &'e Type) -> Option<Vec<Val>> {
        let (over, count) = self.over(list, true, &[init, f])?;
        let before = self.held.len();
        let vals = self.go_as(init, ty)?;
        let id = self.id(ty);
        let vars: Vec<Var> = vals.iter().map(|v| self.b.var(self.b.kind(*v))).collect();
        self.set_all(&vars, &vals);
        for var in &vars {
            if self.b.var_kind(*var) == Kind::Ptr {
                self.held.push(crate::own::Held::Temp(*var));
            }
        }
        let value = self.held.len();
        let f = self.given_function(f)?;
        let turn = self.turn(&over, count);
        // The function gets what there is, and gives what there will be.
        let now: Vec<Val> = vars.iter().map(|var| self.b.get(*var)).collect();
        for var in &vars {
            if self.b.var_kind(*var) == Kind::Ptr {
                let null = self.b.zero(Kind::Ptr);
                self.b.set(*var, null);
            }
        }
        if let Some(vals) = self.apply(&f, vec![(id, now, true), (turn.ty, turn.item.clone(), false)], ty) {
            self.set_all(&vars, &vals);
            self.b.jump(turn.top, vec![]);
        }
        self.done(&turn);
        self.give_back(value);
        let vals = vars.iter().map(|var| self.b.get(*var)).collect();
        self.forget(before);
        Some(vals)
    }

    fn set_all(&mut self, vars: &[Var], vals: &[Val]) {
        vars.iter().zip(vals).for_each(|(var, v)| self.b.set(*var, *v));
    }

    fn ask(&mut self, name: &str, list: &'e Expr, f: &'e Expr, result: &'e Type) -> Option<Vec<Val>> {
        let (over, count) = self.over(list, true, &[f])?;
        let f = self.given_function(f)?;
        let found = self.b.var(Kind::Int);
        let zero = self.b.int(0);
        self.b.set(found, zero);
        let turn = self.turn(&over, count);
        let mut end = None;
        if let Some(vals) = self.apply(&f, vec![(turn.ty, turn.item.clone(), false)], result) {
            let stop = self.b.block();
            match name {
                "list.all" => self.b.branch(vals[0], turn.top, stop),
                _ => self.b.branch(vals[0], stop, turn.top),
            }
            self.enter(stop);
            if name == "list.count" {
                let n = self.b.get(found);
                let n = self.add(n, 1);
                self.b.set(found, n);
                self.b.jump(turn.top, vec![]);
            } else {
                let yes = self.b.bool(name == "list.any");
                self.meet(&mut end, vec![yes]);
            }
        }
        self.done(&turn);
        if name == "list.count" {
            return Some(vec![self.b.get(found)]);
        }
        let no = self.b.bool(name == "list.all");
        self.meet(&mut end, vec![no]);
        self.met(end)
    }

    fn find(&mut self, name: &str, list: &'e Expr, f: &'e Expr, result: &'e Type, ty: &'e Type) -> Option<Vec<Val>> {
        // The interpreter makes the list for `position`, and says when that is too long.
        let (over, count) = self.over(list, name == "list.find", &[f])?;
        let f = self.given_function(f)?;
        let id = self.id(ty);
        let turn = self.turn(&over, count);
        let mut end = None;
        if let Some(vals) = self.apply(&f, vec![(turn.ty, turn.item.clone(), false)], result) {
            let stop = self.b.block();
            self.b.branch(vals[0], stop, turn.top);
            self.enter(stop);
            let what = if name == "list.find" { turn.item.clone() } else { vec![turn.at] };
            self.retain(&what);
            let some = self.variant(id, 1, what);
            self.meet(&mut end, some);
        }
        self.done(&turn);
        let none = self.variant(id, 0, vec![]);
        self.meet(&mut end, none);
        self.met(end)
    }

    /// The key of each item goes into a list, and the runtime does the rest.
    fn combine(&mut self, how: How, list: &'e Expr, f: &'e Expr, result: &'e Type, ty: &'e Type) -> Option<Vec<Val>> {
        let (over, count) = self.over(list, false, &[f])?;
        let f = self.given_function(f)?;
        let Over::Items(id, items, _) = over else { return self.broken("a list") };
        let keys = self.id(&Type::List(Box::new(result.clone())));
        let room = self.b.int(0);
        let new = self.new_list(keys, room);
        let all = self.temp(new);
        let mut spot = Self::var_spot(all, keys);
        let turn = self.turn(&over, count);
        if let Some(vals) = self.apply(&f, vec![(turn.ty, turn.item.clone(), false)], result) {
            self.push(&mut spot, &vals);
            self.b.jump(turn.top, vec![]);
        }
        self.done(&turn);
        let (all, out) = (self.b.get(all), self.id(ty));
        Some(self.call(What::Combine(how), &[(id, vec![items]), (keys, vec![all])], out))
    }

    fn map_inside(&mut self, name: &str, value: &'e Expr, f: &'e Expr, result: &'e Type, ty: &'e Type) -> Option<Vec<Val>> {
        let mark = self.held.len();
        let vals = self.look(value, &[f], None)?;
        let f = self.given_function(f)?;
        let (from, to) = (self.id(&value.ty), self.id(ty));
        let (full, empty) = if name == "result.map" { (0, 1) } else { (1, 0) };
        let (yes, no) = (self.b.block(), self.b.block());
        let good = self.is_variant(from, &vals, full);
        self.b.branch(good, yes, no);
        let waits = self.held[mark..].to_vec();
        let mut end = None;
        self.enter(yes);
        let (item, inside) = self.payload(from, &vals, full, 0);
        self.adopt(mark, &inside);
        if let Some(vals) = self.apply(&f, vec![(item, inside, true)], result) {
            let out = if name == "option.and_then" { vals } else { self.variant(to, full, vals) };
            self.give_back(mark);
            self.meet(&mut end, out);
        }
        self.held.truncate(mark);
        self.held.extend(waits);
        self.enter(no);
        let mut inside = vec![];
        if name == "result.map" {
            (_, inside) = self.payload(from, &vals, empty, 0);
            self.adopt(mark, &inside);
        }
        let out = self.variant(to, empty, inside);
        self.give_back(mark);
        self.meet(&mut end, out);
        self.met(end)
    }
}
