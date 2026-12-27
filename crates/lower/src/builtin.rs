//! Builtins that are given no function. The runtime does most of them. What only looks at a few components is written here.
use crate::Lower;
use tanda_core::builtins::{self, Run};
use tanda_core::hir::{Expr, Place};
use tanda_core::Type;
use tanda_ir::{Cmp, IntOp, Kind, Mem, One, Op, OverOp, Val, ASCII, LEN};
use tanda_layout::What;

impl<'e> Lower<'e> {
    pub fn builtin(&mut self, id: u16, types: &[Type], change: Option<&'e Place>, args: &'e [Expr], ty: &'e Type) -> Option<Vec<Val>> {
        let Some(b) = builtins::ALL.get(id as usize) else { return self.broken("a builtin that is not there") };
        if let Some(place) = change {
            return self.change_with(id, types, place, args, ty);
        }
        if b.run == Run::Machine {
            return self.machine(b.name, args, ty);
        }
        if let Some(done) = self.get_or(b.name, args) {
            return done;
        }
        let mark = self.held.len();
        let mut all = vec![];
        let later: Vec<&Expr> = args.iter().collect();
        for (i, arg) in args.iter().enumerate() {
            let vals = self.look(arg, &later[i + 1..], None)?;
            all.push((self.id(&arg.ty), vals));
        }
        let out = self.id(ty);
        let vals = match b.name.split_once('.') {
            Some(("option" | "result", what)) => self.inside_of(what, &all, out, mark),
            _ => self.small(b.name, &all, out),
        };
        let vals = match vals {
            Some(vals) => vals,
            None => self.call(What::Builtin(id, types.to_vec()), &all, out),
        };
        if self.b.here() == crate::NOWHERE {
            return None;
        }
        self.give_back(mark);
        Some(vals)
    }

    /// Builtins of Option and Result. All arguments have run.
    fn inside_of(&mut self, what: &str, args: &[(u32, Vec<Val>)], out: u32, mark: usize) -> Option<Vec<Val>> {
        let (id, vals) = &args[0];
        let option = matches!(self.type_of(*id), Type::Option(_));
        let (empty, full) = if option { (0, 1) } else { (1, 0) };
        match what {
            "is_some" | "is_ok" => return Some(vec![self.is_variant(*id, vals, full)]),
            "is_none" | "is_err" => return Some(vec![self.is_variant(*id, vals, empty)]),
            "expect" => {
                let bad = self.is_variant(*id, vals, empty);
                self.fail_when(bad, |me| {
                    let site = me.site();
                    me.fail("fail_text", vec![args[1].1[0], site]);
                });
                let (_, inside) = self.payload(*id, vals, full, 0);
                self.adopt(mark, &inside);
                return Some(inside);
            }
            _ => {}
        }
        // What it gives when there is a value, and when not
        let (yes, no) = (self.b.block(), self.b.block());
        let good = self.is_variant(*id, vals, full);
        self.b.branch(good, yes, no);
        let waits = self.held[mark..].to_vec();
        let mut end = None;
        for (block, variant) in [(yes, full), (no, empty)] {
            self.held.truncate(mark);
            self.held.extend(&waits);
            self.enter(block);
            let (_, inside) = if option && variant == empty { (0, vec![]) } else { self.payload(*id, vals, variant, 0) };
            let there = variant == full;
            let new = match what {
                "or" => {
                    let new = if there { inside } else { args[1].1.clone() };
                    self.adopt(mark, &new);
                    new
                }
                "ok_or" => {
                    let new = if there { inside } else { args[1].1.clone() };
                    self.adopt(mark, &new);
                    self.variant(out, if there { 0 } else { 1 }, new)
                }
                "ok" | "err" if there == (what == "ok") => {
                    self.adopt(mark, &inside);
                    self.variant(out, 1, inside)
                }
                "ok" | "err" => self.variant(out, 0, vec![]),
                _ => return self.broken("a builtin of Option or Result that is not known here"),
            };
            self.give_back(mark);
            self.meet(&mut end, new);
        }
        self.met(end)
    }

    /// Builtins that are a few instructions, or None
    fn small(&mut self, name: &str, args: &[(u32, Vec<Val>)], out: u32) -> Option<Vec<Val>> {
        let first = args.first().and_then(|(_, vals)| vals.first()).copied();
        Some(match (name, first) {
            ("list.len" | "bytes.len" | "map.len", Some(list)) => vec![self.b.load(Mem::Int, list, LEN)],
            ("list.is_empty" | "str.is_empty" | "map.is_empty", Some(list)) => {
                let (len, zero) = (self.b.load(Mem::Int, list, LEN), self.b.int(0));
                vec![self.b.cmp(Cmp::Eq, len, zero)]
            }
            ("list.first" | "list.last" | "list.get", Some(list)) => {
                let len = self.b.load(Mem::Int, list, LEN);
                let at = match name {
                    "list.first" => self.b.int(0),
                    "list.last" => {
                        let one = self.b.int(1);
                        self.b.one(Op::Bin(IntOp::Sub, len, one), Kind::Int)
                    }
                    _ => {
                        // A negative position counts from the end.
                        let at = args[1].1[0];
                        let zero = self.b.int(0);
                        let below = self.b.cmp(Cmp::Lt, at, zero);
                        let back = self.b.one(Op::Bin(IntOp::Add, at, len), Kind::Int);
                        self.b.one(Op::Select(below, back, at), Kind::Int)
                    }
                };
                let good = self.b.cmp(Cmp::Ult, at, len);
                let (yes, no) = (self.b.next(), self.b.next());
                self.b.branch(good, yes, no);
                self.b.go_to(yes);
                let item = self.item(args[0].0, list, at);
                self.retain(&item);
                let mut end = None;
                let some = self.variant(out, 1, item);
                self.meet(&mut end, some);
                self.b.go_to(no);
                let none = self.variant(out, 0, vec![]);
                self.meet(&mut end, none);
                return self.met(end);
            }
            ("str", Some(x)) if matches!(self.type_of(args[0].0), Type::Int | Type::Bool | Type::Float) => {
                let args = [vec![self.b.int(args[0].0 as i64)], self.words(&[x])].concat();
                self.rt("show", args, &[])
            }
            ("str.len", Some(text)) => {
                // The runtime counts the characters of others, and the steps of long ones.
                let marks = self.b.load(Mem::Tag, text, 12);
                let ascii = self.b.int(ASCII as i64);
                let marks = self.b.one(Op::Bin(IntOp::And, marks, ascii), Kind::Int);
                let zero = self.b.int(0);
                let marked = self.b.cmp(Cmp::Ne, marks, zero);
                let (len, light) = (self.b.load(Mem::Int, text, LEN), self.b.int(1024));
                let short = self.b.cmp(Cmp::Lt, len, light);
                let no = self.b.bool(false);
                let good = self.b.one(Op::Select(marked, short, no), Kind::Bool);
                let id = builtins::find(name)?.0;
                let args = args.to_vec();
                vec![self.or_else(good, len, |me| me.call(What::Builtin(id, vec![]), &args, out)[0])]
            }
            ("map.has", Some(map)) => vec![self.find_key(args[0].0, map, &args[1].1).0],
            ("map.get", Some(map)) => return self.get_key(args[0].0, map, &args[1].1, out),
            ("int.float", Some(x)) => vec![self.b.one(Op::One(One::ToFloat, x), Kind::Float)],
            ("float.abs", Some(x)) => vec![self.b.one(Op::One(One::FloatAbs, x), Kind::Float)],
            ("float.sqrt", Some(x)) => vec![self.b.one(Op::One(One::Sqrt, x), Kind::Float)],
            ("min" | "max", Some(a)) if self.type_of(args[0].0) == Type::Int => {
                let b = args[1].1[0];
                let other = self.b.cmp(if name == "min" { Cmp::Lt } else { Cmp::Gt }, b, a);
                vec![self.b.one(Op::Select(other, b, a), Kind::Int)]
            }
            ("int.abs", Some(x)) => {
                let zero = self.b.int(0);
                let back = self.b.many(Op::Over(OverOp::Sub, zero, x), &[Kind::Int, Kind::Bool]);
                let good = self.b.one(Op::One(One::Not, back[1]), Kind::Bool);
                let below = self.b.cmp(Cmp::Lt, x, zero);
                let abs = self.b.one(Op::Select(below, back[0], x), Kind::Int);
                // The runtime has the words for the only number that has none.
                let id = builtins::find(name)?.0;
                let args = args.to_vec();
                vec![self.or_else(good, abs, |me| me.call(What::Builtin(id, vec![]), &args, out)[0])]
            }
            _ => return None,
        })
    }

    /// A builtin that changes a place
    fn change_with(&mut self, id: u16, types: &[Type], place: &'e Place, args: &'e [Expr], ty: &'e Type) -> Option<Vec<Val>> {
        let mark = self.held.len();
        let name = builtins::ALL[id as usize].name;
        let later: Vec<&Expr> = args.iter().collect();
        let indexes = self.indexes(place, &later)?;
        if let ("list.push", [value]) = (name, args) {
            let vals = self.go(value)?;
            self.hold(&vals);
            let mut spot = self.walk(place, &indexes)?;
            if spot.in_reach() {
                self.given(mark, &vals);
                self.push(&mut spot, &vals);
                self.give_back(mark);
                return Some(vec![]);
            }
            let all = [spot.left(&indexes), vec![(self.id(&value.ty), vals)]].concat();
            return self.change_far(&mut spot, id, types, &all, ty, mark);
        }
        let mut all = vec![];
        for (i, arg) in args.iter().enumerate() {
            let vals = self.look(arg, &later[i + 1..], Some(place.slot))?;
            all.push((self.id(&arg.ty), vals));
        }
        let mut spot = self.walk(place, &indexes)?;
        if spot.in_reach() && name == "list.pop" {
            let out = self.pop(&mut spot, ty)?;
            self.give_back(mark);
            return Some(out);
        }
        if spot.in_reach() && name == "list.extend" {
            let other = all[0].1[0];
            self.extend(&mut spot, other);
            let n = self.weight(&args[0].ty, other);
            self.steps_by(n);
            self.give_back(mark);
            return Some(vec![]);
        }
        if spot.in_reach() && name == "map.insert" {
            self.insert(&mut spot, &all[0].1, &all[1].1, mark);
            self.give_back(mark);
            return Some(vec![]);
        }
        let all = [spot.left(&indexes), all].concat();
        self.change_far(&mut spot, id, types, &all, ty, mark)
    }

    /// Lets the runtime do it.
    fn change_far(
        &mut self,
        spot: &mut crate::place::Spot,
        id: u16,
        types: &[Type],
        args: &[(u32, Vec<Val>)],
        ty: &Type,
        mark: usize,
    ) -> Option<Vec<Val>> {
        let what = What::Change(id, types.to_vec(), spot.path());
        let result = self.id(ty);
        let out = self.change(spot, what, args, result);
        self.give_back(mark);
        Some(out)
    }
}
