//! `call`, `change` and `next_pair`: builtins and everything on maps and Json. What costs steps is counted here, in the same order as in
//! `crates/vm/src/exec.rs`: after the work, and nothing when it fails.
use crate::convert::{retain_words, store_at, words_at};
use crate::heap::{self, ascii, bytes, len, load, store, text, value_at, value_of, write};
use crate::run::Rt;
use crate::value::{self, bounds, error, fault, position, too_large, weight, Fault, Way};
use std::cmp::Ordering;
use std::sync::Arc;
use tanda_core::ast::BinOp;
use tanda_core::builtins::{self, Cost, Run};
use tanda_core::value::{Key, Map};
use tanda_core::{Type, Value};
use tanda_ir::{Mem, HEAD, LEN};
use tanda_layout::{Call, Form, How, Step, What};
use tanda_std::Lib;

/// The most values that a builtin puts in one list, whatever the limits are, as in `crates/std`
const MAX_ITEMS: usize = 10_000_000;

/// What is looked up once for a call: the code of its builtin
pub struct Ready {
    name: &'static str,
    lib: Option<Lib>,
    host: bool,
    cost: Cost,
    /// What works on the blocks themselves, in `lists.rs`
    fast: Option<crate::lists::Fast>,
}

impl Ready {
    pub fn new(call: &Call) -> Ready {
        let (What::Builtin(id, _) | What::Change(id, ..)) = &call.what else {
            return Ready { name: "", lib: None, host: false, cost: Cost::Free, fast: None };
        };
        let builtin = &builtins::ALL[*id as usize];
        let lib = if builtin.run == Run::Pure { tanda_std::lookup(builtin.name) } else { None };
        Ready {
            name: builtin.name,
            lib,
            host: builtin.run == Run::Host,
            cost: builtins::cost(builtin.name),
            fast: crate::lists::find(builtin.name),
        }
    }
}

type Words = Vec<u64>;

// SAFETY of all blocks in this file: the words are what the tables of the program say, which is what who calls the table promises.

impl Rt<'_> {
    /// How many words the arguments of a call are, with its place
    fn width_of(&self, call: &Call) -> usize {
        call.place.iter().chain(&call.args).map(|ty| self.run.width(*ty)).sum()
    }

    pub fn call_of(&self, id: u64) -> &Call {
        &self.run.tables.calls[id as usize]
    }

    /// The result of a call, whose arguments stand in the area
    pub fn call(&self, id: u64) -> Result<Words, Fault> {
        let call = self.call_of(id);
        let words = self.area(self.width_of(call)).to_vec();
        let result = self.called(id, call, &words);
        // What was converted on the way took time, and no steps.
        self.hurry(0);
        result
    }

    fn called(&self, id: u64, call: &Call, words: &[u64]) -> Result<Words, Fault> {
        let run = self.run;
        // SAFETY: see above.
        unsafe {
            let args = || self.values(&call.args, words);
            match &call.what {
                What::Builtin(_, types) => self.builtin(&run.calls[id as usize], call, types, words),
                What::NewMap => run.words_of(call.result, &Value::Map(Arc::default())),
                What::Index => {
                    let args = args();
                    run.words_of(call.result, &value::index(&args[0], &args[1])?)
                }
                What::JsonField(name) => run.words_of(call.result, &value::json_field(value_of(words[0] as *mut u8), name)?),
                What::Slice => self.slice(call, words),
                What::ToJson => {
                    let mut value = run.to_value(call.args[0], words);
                    let kind = value::is_json(&run.entry(call.args[0]).ty);
                    match kind {
                        // It refuses what is too deep.
                        None => value = tanda_std::to_data(value)?,
                        Some(true) => {
                            let mut cost = 0;
                            value::nested(&value, 0, &mut cost)?;
                            self.hurry(cost);
                        }
                        Some(false) => {}
                    }
                    self.pay(weight(&value))?;
                    run.words_of(call.result, &value)
                }
                What::JsonItems => match value_of(words[0] as *mut u8) {
                    list @ Value::List(_) => run.words_of(call.result, list),
                    other => Err(error("R004", format!("expected a list, found {}", value::show(other)))),
                },
                What::Combine(how) => self.combine(*how, call, words),
                What::Change(..) | What::Set(..) | What::Entry | What::NextPair => Err(fault("a call that changes nothing")),
            }
        }
    }

    unsafe fn values(&self, types: &[u32], words: &[u64]) -> Vec<Value> {
        let mut at = 0;
        let value = |ty: &u32| {
            let from = at;
            at += self.run.width(*ty);
            self.run.to_value(*ty, &words[from..at])
        };
        types.iter().map(value).collect()
    }

    /// Refuses a value that is larger than the limits.
    fn fits(&self, value: &Value) -> Result<(), Fault> {
        match value {
            Value::List(items) => self.few_enough(items.len()),
            Value::Map(map) => self.few_enough(map.len()),
            Value::Str(text) => self.short_enough(text.len()),
            Value::Bytes(bytes) => self.short_enough(bytes.len()),
            _ => Ok(()),
        }
    }

    pub fn few_enough(&self, items: usize) -> Result<(), Fault> {
        if items > self.run.limits.items {
            return Err(too_large(self.run.limits.items));
        }
        Ok(())
    }

    unsafe fn builtin(&self, ready: &Ready, call: &Call, types: &[Type], words: &[u64]) -> Result<Words, Fault> {
        if let Some(result) = ready.fast.and_then(|fast| self.fast(fast, call, types, words)) {
            return result;
        }
        if let Some(result) = self.direct(ready.name, call, words) {
            return result;
        }
        let args = self.values(&call.args, words);
        let value = match ready.lib {
            Some(Lib::Pure(run)) => run(&args, types)?,
            None if ready.host => self.run.host.call(ready.name, &args, types)?,
            _ => return Err(fault("a builtin")),
        };
        self.fits(&value)?;
        if ready.cost != Cost::Free {
            self.pay(args.iter().map(weight).sum::<usize>() + weight(&value))?;
        }
        if ready.host {
            self.look()?;
        }
        self.run.words_of(call.result, &value)
    }

    /// Builtins that look at one place. They are free, so they may not copy a list or data to do it.
    unsafe fn direct(&self, name: &str, call: &Call, words: &[u64]) -> Option<Result<Words, Fault>> {
        let run = self.run;
        let whole = |x: i64| Ok(vec![x as u64]);
        let first = || words[0] as *mut u8;
        let second = |i: usize| words[run.width(call.args[0]) + i] as i64;
        let some = |place: Option<Words>| match place {
            Some(words) => run.close(call.result, 1, words),
            None => run.close(call.result, 0, vec![]),
        };
        let item = |i: Option<usize>| {
            some(i.map(|i| {
                let words = words_at(run.heap.item(first(), i), &run.heap.shape(first()).parts);
                retain_words(run.parts(run.item(call.args[0])), &words);
                words
            }))
        };
        Some(match name {
            "list.len" | "bytes.len" => whole(len(first()) as i64),
            "list.is_empty" | "str.is_empty" => whole(i64::from(len(first()) == 0)),
            "list.first" => item((len(first()) > 0).then_some(0)),
            "list.last" => item(len(first()).checked_sub(1)),
            "list.get" => item(position(second(0), len(first())).ok()),
            "str.len" => {
                let text = first();
                let n = if ascii(text) { len(text) } else { heap::text(text).chars().count() };
                self.pay(len(text) / 1024).map(|()| vec![n as u64])
            }
            "bytes.get" => {
                let byte = usize::try_from(second(0)).ok().and_then(|at| bytes(first()).get(at));
                some(byte.map(|b| vec![u64::from(*b)]))
            }
            "bytes.int_be" | "bytes.int_le" => number(bytes(first()), second(0), second(1), name == "bytes.int_le").map(|n| vec![n as u64]),
            _ if name.starts_with("option.") || name.starts_with("result.") => self.variant(name, call, words),
            _ => return None,
        })
    }

    /// Option and Result
    unsafe fn variant(&self, name: &str, call: &Call, words: &[u64]) -> Result<Words, Fault> {
        let (run, ty) = (self.run, call.args[0]);
        let (which, inside) = run.open(ty, &words[..run.width(ty)]);
        let other = &words[run.width(ty)..];
        // The components of the value that was asked for, with references of their own
        let own = |of: u32, words: Words| {
            retain_words(run.parts(of), &words);
            words
        };
        let field = |variant: u32| match &run.entry(ty).form {
            Form::Plain { inside, .. } => *inside,
            Form::Tagged(variants) => variants[variant as usize].fields[0],
            _ => panic!("a type without variants"),
        };
        match name {
            "option.is_some" | "result.is_err" => Ok(vec![u64::from(which)]),
            "option.is_none" | "result.is_ok" => Ok(vec![u64::from(which == 0)]),
            "option.or" | "result.or" => {
                let good = u32::from(name == "option.or");
                Ok(own(call.result, if which == good { inside } else { other.to_vec() }))
            }
            "option.expect" if which == 1 => Ok(own(call.result, inside)),
            "option.expect" => Err(error("R008", text(other[0] as *mut u8))),
            "option.ok_or" if which == 1 => run.close(call.result, 0, own(field(1), inside)),
            "option.ok_or" => run.close(call.result, 1, own(call.args[1], other.to_vec())),
            "result.ok" | "result.err" => {
                let wanted = u32::from(name == "result.err");
                if which == wanted {
                    run.close(call.result, 1, own(field(wanted), inside))
                } else {
                    run.close(call.result, 0, vec![])
                }
            }
            _ => Err(fault("a builtin of Option or Result")),
        }
    }

    /// `x[a..b]`
    unsafe fn slice(&self, call: &Call, words: &[u64]) -> Result<Words, Fault> {
        let (heap, p) = (&self.run.heap, words[0] as *mut u8);
        let (a, b) = (words[1] as i64, words[2] as i64);
        let new = match &self.run.entry(call.args[0]).ty {
            Type::List(_) => {
                let part = bounds(a, b, len(p), "a list")?;
                self.pay(part.len() / 32)?;
                heap.part(p, part.start, part.len(), 0)?
            }
            Type::Bytes => {
                let part = &bytes(p)[bounds(a, b, len(p), "data")?];
                self.pay(part.len() / 1024)?;
                heap.new_text(part)?
            }
            Type::Str if ascii(p) => {
                let part = &bytes(p)[bounds(a, b, len(p), "a text")?];
                self.pay(part.len() / 1024)?;
                heap.new_text(part)?
            }
            Type::Str => {
                let text = text(p);
                let part = bounds(a, b, text.chars().count(), "a text")?;
                let mut starts = text.char_indices().map(|(i, _)| i).chain([text.len()]);
                let start = starts.nth(part.start).unwrap_or(text.len());
                let end = if part.is_empty() { start } else { starts.nth(part.len() - 1).unwrap_or(text.len()) };
                self.hurry(text.len() / 1024);
                self.pay((end - start) / 1024)?;
                heap.new_text(&text.as_bytes()[start..end])?
            }
            _ => return Err(fault("a list or a text")),
        };
        Ok(vec![new as u64])
    }

    /// The end of `sort_by` and its relatives, when the key of every item is known. The items stay in the form of compiled code.
    unsafe fn combine(&self, how: How, call: &Call, words: &[u64]) -> Result<Words, Fault> {
        let (run, heap) = (self.run, &self.run.heap);
        let (list, keys) = (words[0] as *mut u8, words[1] as *mut u8);
        let (n, item) = (len(list), run.item(call.args[0]));
        if n != len(keys) {
            return Err(fault("a key for each item"));
        }
        let picked = |order: Vec<u32>| self.picked(list, order.into_iter().map(|i| i as usize)).map(|new| new as u64);
        let key = run.item(call.args[1]);
        // The keys in the form of the interpreter, when they have no order of their own here
        let values = || match run.to_value(call.args[1], &words[1..2]) {
            Value::List(keys) => Ok(keys),
            _ => Err(fault("a list")),
        };
        let every = 0..n as u32;
        let result = match how {
            How::Partition => {
                let key = |i: &u32| load(heap.item(keys, *i as usize), Mem::Bool) != 0;
                let (yes, no): (Vec<u32>, Vec<u32>) = every.partition(key);
                let yes = picked(yes)?;
                match picked(no) {
                    Ok(no) => vec![yes, no],
                    Err(error) => {
                        heap.release(yes as *mut u8);
                        return Err(error);
                    }
                }
            }
            How::Sort => {
                let order = match run.looks(key) {
                    Some(looks) => looks.sorted(heap, keys),
                    None => {
                        let (mut order, keys) = (every.collect::<Vec<_>>(), values()?);
                        order.sort_by(|a, b| tanda_std::compare(&keys[*a as usize], &keys[*b as usize]));
                        order
                    }
                };
                vec![picked(order)?]
            }
            How::Min | How::Max => {
                let better = if how == How::Min { Ordering::Less } else { Ordering::Greater };
                let best = match run.looks(key) {
                    Some(looks) => looks.best(heap, keys, better),
                    None => {
                        let keys = values()?;
                        (0..n).reduce(|a, b| if tanda_std::compare(&keys[b], &keys[a]) == better { b } else { a })
                    }
                };
                match best {
                    Some(i) => run.close(call.result, 1, self.item_words(item, list, i))?,
                    None => run.close(call.result, 0, vec![])?,
                }
            }
            How::Group if run.looks(key).is_some() => {
                let Some(looks) = run.looks(key) else { return Err(fault("a key")) };
                let (firsts, which) = looks.groups(heap, keys);
                // A map still holds values of the interpreter.
                let mut lists = vec![vec![]; firsts.len()];
                for (i, group) in which.into_iter().enumerate() {
                    let words = words_at(heap.item(list, i), &heap.shape(list).parts);
                    lists[group as usize].push(run.to_value(item, &words));
                }
                let mut map = Map::with_capacity_and_hasher(firsts.len(), Default::default());
                for (first, list) in firsts.into_iter().zip(lists) {
                    let words = words_at(heap.item(keys, first as usize), &heap.shape(keys).parts);
                    map.insert(Key(run.to_value(key, &words)), Value::list(list));
                }
                run.words_of(call.result, &Value::Map(Arc::new(map)))?
            }
            How::Group => {
                let values = self.values(&call.args, words);
                let [Value::List(list), Value::List(keys)] = &values[..] else { return Err(fault("a list")) };
                let mut groups: Map<Vec<Value>> = Map::default();
                for (key, item) in keys.iter().zip(list.iter()) {
                    groups.entry(Key(key.clone())).or_default().push(item.clone());
                }
                let map = groups.into_iter().map(|(k, v)| (k, Value::list(v))).collect();
                run.words_of(call.result, &Value::Map(Arc::new(map)))?
            }
        };
        self.hurry(n / 8);
        self.pay(n / 32).inspect_err(|_| run.release_words(run.parts(call.result), &result))?;
        Ok(result)
    }

    /// The next entry of a map as key and value, or None at the end
    pub fn next_pair(&self, id: u64, map: *mut u8, at: u64) -> Result<Option<Words>, Fault> {
        let call = self.call_of(id);
        // SAFETY: see above.
        let Value::Map(map) = (unsafe { value_of(map) }) else { return Err(fault("a map")) };
        let Some((key, value)) = map.get_index(at as usize) else { return Ok(None) };
        let words = self.run.words_of(call.result, &Value::Tuple(Arc::new(vec![key.0.clone(), value.clone()])))?;
        self.hurry(0);
        Ok(Some(words))
    }

    // Changing a place

    /// The arguments stand in the area behind the place. Gives the place as it is now, whatever happened, and the result.
    pub fn change(&self, id: u64) -> (Words, Result<Words, Fault>) {
        let call = self.call_of(id);
        let mut root = self.area(self.width_of(call)).to_vec();
        let args = root.split_off(call.place.map_or(0, |ty| self.run.width(ty)));
        // SAFETY: see above.
        let result = unsafe { self.changed(id, call, &mut root, &args) };
        self.hurry(0);
        (root, result)
    }

    unsafe fn changed(&self, id: u64, call: &Call, root: &mut [u64], words: &[u64]) -> Result<Words, Fault> {
        let run = self.run;
        let steps: &[Step] = match &call.what {
            What::Change(_, _, path) | What::Set(path, _) => path,
            What::Entry => &[],
            _ => return Err(fault("a call that changes something")),
        };
        // The indexes of the path come first.
        let indexes = steps.iter().filter(|step| matches!(step, Step::Index)).count();
        let mut before: usize = 0;
        let mut path = vec![];
        for step in steps {
            path.push(match step {
                Step::Field(i) => Way::Field(*i as usize),
                Step::Index => {
                    let ty = call.args[path.iter().filter(|w| matches!(w, Way::At(_))).count()];
                    let from = before;
                    before += run.width(ty);
                    Way::At(run.to_value(ty, &words[from..before]))
                }
            });
        }
        let (types, words) = (&call.args[indexes..], &words[before..]);
        let mut spot = Spot { ty: call.place.ok_or_else(|| fault("a place"))?, at: root.iter_mut().map(Component::word).collect() };
        let rest = &path[self.go(&mut spot, &path)?..];
        let above = above(&run.entry(spot.ty).ty, rest);
        match &call.what {
            What::Entry => {
                let args = self.values(types, words);
                let mut cost = 0;
                let Value::Map(map) = self.own_value(&spot)? else { return Err(fault("a map")) };
                let map = value::entries(map, &mut cost);
                map.insert(Key(args[0].clone()), args[1].clone());
                self.hurry(cost);
                self.few_enough(map.len()).map(|()| vec![])
            }
            What::Set(_, op) => self.set(&spot, rest, *op, types[0], words, above).map(|()| vec![]),
            _ => {
                let ready = &run.calls[id as usize];
                if let (Type::List(_), true) = (&run.entry(spot.ty).ty, rest.is_empty()) {
                    return self.change_list(ready, call, &spot, types, words);
                }
                let args = self.values(types, words);
                self.change_value(ready, call, &spot, rest, &args, above)
            }
        }
    }

    /// Goes along the path as long as it leads through values in the form of compiled code. Lists and boxes on the way belong to nobody
    /// else after this. Gives how many steps it went.
    unsafe fn go(&self, spot: &mut Spot, path: &[Way]) -> Result<usize, Fault> {
        let (run, heap) = (self.run, &self.run.heap);
        for (done, step) in path.iter().enumerate() {
            let entry = run.entry(spot.ty);
            match (&entry.form, &entry.ty, step) {
                (Form::Group(ids), _, Way::Field(i)) => {
                    if entry.boxed.is_some() {
                        let p = spot.at[0].take() as *mut u8;
                        let p = heap.own_box(p)?;
                        spot.at[0].put(p as u64);
                        spot.at = Component::all(p.add(HEAD as usize), &heap.shape(p).parts);
                    }
                    let from: usize = ids[..*i].iter().map(|id| run.width(*id)).sum();
                    spot.ty = ids[*i];
                    spot.at = spot.at[from..from + run.width(spot.ty)].to_vec();
                }
                (Form::One, Type::List(_), Way::At(i)) => {
                    let p = spot.at[0].get() as *mut u8;
                    let Value::Int(i) = *i else { return Err(error("R002", "a list is read by position")) };
                    let i = position(i, len(p))?;
                    let p = self.own_list(&spot.at[0], 0)?;
                    spot.ty = run.item(spot.ty);
                    spot.at = Component::all(heap.item(p, i), &heap.shape(p).parts);
                }
                _ => return Ok(done),
            }
        }
        Ok(path.len())
    }

    /// The list in this place, which nobody else has after this
    unsafe fn own_list(&self, place: &Component, more: usize) -> Result<*mut u8, Fault> {
        let (p, copied) = self.run.heap.own_list(place.take() as *mut u8, more)?;
        place.put(p as u64);
        self.hurry(copied / 32);
        Ok(p)
    }

    /// The map or Json in this place, to change it
    unsafe fn own_value<'v>(&self, spot: &Spot) -> Result<&'v mut Value, Fault> {
        if !matches!(self.run.entry(spot.ty).ty, Type::Json | Type::Map(..)) {
            return Err(fault("a map"));
        }
        let p = self.run.heap.own_box(spot.at[0].take() as *mut u8)?;
        spot.at[0].put(p as u64);
        Ok(&mut *value_at(p))
    }

    unsafe fn set(&self, spot: &Spot, rest: &[Way], op: Option<BinOp>, ty: u32, words: &[u64], above: usize) -> Result<(), Fault> {
        let run = self.run;
        let mut cost = 0;
        // The error comes after the errors of the place.
        let deep = if run.entry(ty).ty == Type::Json { value::nested(value_of(words[0] as *mut u8), above, &mut cost) } else { Ok(()) };
        if !rest.is_empty() {
            let result = value::set(self.own_value(spot)?, rest, op, run.to_value(ty, words), &run.limits, &mut cost);
            self.hurry(cost);
            return result.and(deep);
        }
        self.hurry(cost);
        let new: Words = match (op, &run.entry(ty).ty) {
            (None, _) => {
                retain_words(run.parts(ty), words);
                words.to_vec()
            }
            (Some(op), Type::Int) => vec![value::whole(op, spot.at[0].get() as i64, words[0] as i64)? as u64],
            (Some(op), Type::Float) => vec![value::float(op, f64::from_bits(spot.at[0].get()), f64::from_bits(words[0])).to_bits()],
            (Some(BinOp::Add), Type::Str) => {
                let other = words[0] as *mut u8;
                self.short_enough(len(spot.at[0].get() as *mut u8) + len(other))?;
                let (p, copied) = run.heap.add(spot.at[0].take() as *mut u8, other)?;
                self.hurry(copied / 1024);
                vec![p as u64]
            }
            (Some(BinOp::Add), Type::List(_)) => {
                let other = words[0] as *mut u8;
                self.few_enough(len(spot.at[0].get() as *mut u8) + len(other))?;
                let p = self.own_list(&spot.at[0], len(other))?;
                run.heap.extend(p, other);
                return Ok(());
            }
            _ => return Err(fault("two values that can be added")),
        };
        let old: Words = spot.at.iter().map(Component::take).collect();
        spot.at.iter().zip(new).for_each(|(at, word)| at.put(word));
        run.release_words(run.parts(ty), &old);
        deep
    }

    /// `push`, `pop`, `insert`, `remove` and `extend` of a list
    unsafe fn change_list(&self, ready: &Ready, call: &Call, spot: &Spot, types: &[u32], words: &[u64]) -> Result<Words, Fault> {
        let (run, heap) = (self.run, &self.run.heap);
        let item = run.item(spot.ty);
        let n = len(spot.at[0].get() as *mut u8);
        let most = run.limits.items.min(MAX_ITEMS);
        let room = |more: usize| if n + more > most { Err(too_large(most)) } else { Ok(()) };
        let outside = |at: i64| error("R002", format!("no position {at} in a list of {n}"));
        let mut price = if ready.cost == Cost::Place { n / 32 } else { 0 };
        let result = match ready.name {
            "list.push" | "list.insert" => {
                room(1)?;
                let insert = ready.name == "list.insert";
                let at = if insert { words[0] as i64 } else { n as i64 };
                let i = usize::try_from(at).ok().filter(|i| *i <= n).ok_or_else(|| outside(at))?;
                let (ty, value) = if insert { (types[1], &words[1..]) } else { (types[0], words) };
                let p = self.own_list(&spot.at[0], 1)?;
                std::ptr::copy(heap.item(p, i), heap.item(p, i + 1), (n - i) * heap.shape(p).size);
                retain_words(run.parts(ty), value);
                store_at(heap.item(p, i), &heap.shape(p).parts, value);
                write(p, LEN, n as u64 + 1);
                vec![]
            }
            "list.pop" | "list.remove" => {
                let pop = ready.name == "list.pop";
                if pop && n == 0 {
                    return run.close(call.result, 0, vec![]);
                }
                let i = if pop { n - 1 } else { position(words[0] as i64, n).map_err(|_| outside(words[0] as i64))? };
                let p = self.own_list(&spot.at[0], 0)?;
                let taken = words_at(heap.item(p, i), &heap.shape(p).parts);
                std::ptr::copy(heap.item(p, i + 1), heap.item(p, i), (n - i - 1) * heap.shape(p).size);
                write(p, LEN, n as u64 - 1);
                if pop {
                    run.close(call.result, 1, taken)?
                } else {
                    price += run.weight(item, &taken);
                    taken
                }
            }
            "list.extend" => {
                let other = words[0] as *mut u8;
                room(len(other))?;
                let p = self.own_list(&spot.at[0], len(other))?;
                heap.extend(p, other);
                vec![]
            }
            _ => return Err(fault("a builtin that changes a list")),
        };
        if ready.cost != Cost::Free {
            let mut at = 0;
            for ty in types {
                price += run.weight(*ty, &words[at..]);
                at += run.width(*ty);
            }
            self.pay(price).inspect_err(|_| run.release_words(run.parts(call.result), &result))?;
        }
        Ok(result)
    }

    /// A builtin that changes something in a map or in Json
    unsafe fn change_value(
        &self,
        ready: &Ready,
        call: &Call,
        spot: &Spot,
        rest: &[Way],
        args: &[Value],
        above: usize,
    ) -> Result<Words, Fault> {
        let Some(Lib::Change(run)) = ready.lib else { return Err(fault("a builtin")) };
        let (mut cost, mut price) = (0, 0);
        let result = value::walk(self.own_value(spot)?, rest, &mut cost).and_then(|place| {
            let shared = match &*place {
                Value::List(items) => Arc::strong_count(items) > 1,
                Value::Map(map) => Arc::strong_count(map) > 1,
                _ => false,
            };
            if shared {
                cost += weight(place);
            }
            if ready.cost == Cost::Place {
                price = weight(place);
            }
            let value = run(place, args)?;
            match &*place {
                Value::List(items) => self.few_enough(items.len())?,
                Value::Map(map) => self.few_enough(map.len())?,
                _ => {}
            }
            Ok(value)
        });
        if let (Ok(_), "json.set") = (&result, ready.name) {
            value::nested(&args[1], above + 1, &mut cost)?;
        }
        self.hurry(cost);
        let value = result?;
        if ready.cost != Cost::Free {
            self.pay(price + args.iter().map(weight).sum::<usize>() + weight(&value))?;
        }
        self.run.words_of(call.result, &value)
    }
}

/// Where a value is that will be changed: each of its components, in a register that was handed over or in a block
struct Spot {
    ty: u32,
    at: Vec<Component>,
}

#[derive(Clone, Copy)]
struct Component {
    at: *mut u8,
    /// None is a whole word, whatever is in it.
    mem: Option<Mem>,
}

impl Component {
    fn word(word: &mut u64) -> Component {
        Component { at: std::ptr::from_mut(word).cast(), mem: None }
    }
    unsafe fn all(at: *mut u8, parts: &[tanda_ir::PartAt]) -> Vec<Component> {
        parts.iter().map(|p| Component { at: at.add(p.at as usize), mem: Some(p.mem) }).collect()
    }
    fn get(&self) -> u64 {
        // SAFETY: the place is there as long as nobody changes the block that it is in, which only happens on the way to another place.
        unsafe { load(self.at, self.mem.unwrap_or(Mem::Int)) }
    }
    fn put(&self, word: u64) {
        // SAFETY: as above.
        unsafe { store(self.at, self.mem.unwrap_or(Mem::Int), word) }
    }
    /// Nothing is left behind, so whoever fails after this leaves a place that can be freed.
    fn take(&self) -> u64 {
        let word = self.get();
        self.put(0);
        word
    }
}

/// A number without a sign from `size` bytes at `at`, as `crates/std/src/bytes.rs` reads it
fn number(data: &[u8], at: i64, size: i64, little: bool) -> Result<i64, Fault> {
    let start = usize::try_from(at).map_err(|_| error("R002", format!("{at} is negative")))?;
    if !(1..=8).contains(&size) {
        return Err(error("R004", format!("a number has 1 to 8 bytes, not {size}")));
    }
    let part = start.checked_add(size as usize).and_then(|end| data.get(start..end));
    let part = part.ok_or_else(|| error("R002", format!("{size} bytes at {at} are outside of {} bytes", data.len())))?;
    let join = |n: u64, b: &u8| n << 8 | u64::from(*b);
    let n = if little { part.iter().rev().fold(0, join) } else { part.iter().fold(0, join) };
    i64::try_from(n).map_err(|_| error("R001", format!("the number at byte {at} is too large for Int")))
}

/// How many lists and maps of Json data are around the place at the end of this path. A list with the type `[Json]` or a map of such data is
/// none of them: its items are as deep as data may be.
fn above(ty: &Type, path: &[Way]) -> usize {
    let mut levels = 0;
    let mut at = Some(ty);
    for step in path {
        at = match (step, at) {
            (Way::At(_), Some(Type::List(ty) | Type::Map(_, ty))) => Some(ty),
            (Way::At(_), ty) => {
                levels += 1;
                ty
            }
            (Way::Field(i), Some(Type::Tuple(types))) => types.get(*i),
            (Way::Field(i), Some(Type::Record(shape))) => shape.fields.get(*i).map(|(_, ty)| ty),
            (Way::Field(_), _) => None,
        };
    }
    levels
}
