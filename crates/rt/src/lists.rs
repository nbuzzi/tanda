//! Functions of lists, and of texts that become lists, on the blocks themselves. Items are moved as they lie in memory, and nothing becomes
//! a value of the interpreter on the way. `crates/std/src/lists.rs` and `strings.rs` say what each one has to give, and what is not done here
//! still runs there: `None` means that.
//!
//! Unsafe for the same reason as `call.rs`: the words of a call are what the tables of the program say.
use crate::convert::{retain_words, store_at, words_at};
use crate::heap::{ascii, bytes, len, load, read, retain, text, write, Heap};
use crate::run::{Rt, Runtime};
use crate::value::{error, too_large, Fault};
use std::cmp::Ordering;
use std::collections::HashSet;
use std::hash::{BuildHasher, Hash, Hasher};
use tanda_core::value::Seen;
use tanda_core::Type;
use tanda_ir::abi::MOST_PARTS;
use tanda_ir::{Mem, ASCII, ITEMS, LEN};
use tanda_layout::{Call, Form};

/// The most values that a builtin puts in one list, whatever the limits are, as in `crates/std`
pub const MAX_ITEMS: usize = 10_000_000;
/// The largest text that a builtin makes, as there
const MAX_BYTES: usize = 256 << 20;

type Words = Vec<u64>;
type Done = Option<Result<Words, Fault>>;
/// The call, its type parameters and its arguments. Gives the result without counting it.
pub type Fast = unsafe fn(&Rt, &Call, &[Type], &[u64]) -> Done;

pub fn find(name: &str) -> Option<Fast> {
    Some(match name {
        "list.contains" => contains,
        "list.index_of" => index_of,
        "list.sum" => sum,
        "list.min" => |rt, call, _, words| unsafe { best(rt, call, words, Ordering::Less) },
        "list.max" => |rt, call, _, words| unsafe { best(rt, call, words, Ordering::Greater) },
        "list.sort" => sort,
        "list.unique" => unique,
        "list.rev" => rev,
        "list.take" => |rt, call, _, words| unsafe { part(rt, call, words, |len, n| (0, n.min(len))) },
        "list.skip" => |rt, call, _, words| unsafe { part(rt, call, words, |len, n| (n.min(len), len)) },
        "list.flatten" => flatten,
        "list.chunks" => chunks,
        "list.enumerate" => enumerate,
        "list.zip" => zip,
        "list.join" => join,
        "str.lines" => |rt, call, _, words| unsafe { texts(rt, call, text(block(words, 0)).lines().map(str::as_bytes)) },
        "str.words" => words_,
        "str.chars" => chars,
        "str.split" => split,
        "str.csv" => crate::rows::csv,
        _ => return None,
    })
}

impl Rt<'_> {
    /// Does it, and counts what SPEC.md says: the weight of the arguments and of the result, and nothing after an error.
    ///
    /// # Safety
    /// The words are the arguments of this call.
    pub unsafe fn fast(&self, fast: Fast, call: &Call, types: &[Type], words: &[u64]) -> Done {
        let run = self.run;
        let made = match fast(self, call, types, words)? {
            Ok(made) => made,
            Err(error) => return Some(Err(error)),
        };
        let counted = || -> Result<(), Fault> {
            match &run.entry(call.result).ty {
                Type::List(_) => self.few_enough(len(block(&made, 0)))?,
                Type::Str => self.short_enough(len(block(&made, 0)))?,
                _ => {}
            }
            let (mut at, mut price) = (0, run.weight(call.result, &made));
            for ty in &call.args {
                price += run.weight(*ty, &words[at..]);
                at += run.width(*ty);
            }
            self.hurry(price);
            self.pay(price)
        };
        Some(match counted() {
            Ok(()) => Ok(made),
            Err(error) => {
                run.release_words(run.parts(call.result), &made);
                Err(error)
            }
        })
    }

    /// A list of these items of another one, in this order. The type of block is the same.
    ///
    /// # Safety
    /// The list has them.
    pub unsafe fn picked(&self, list: *mut u8, order: impl ExactSizeIterator<Item = usize>) -> Result<*mut u8, Fault> {
        let heap = &self.run.heap;
        let (shape, n) = (heap.shape(list), order.len());
        let new = heap.new_list(read(list, 8), n)?;
        let (from, to, size) = (first(list), first(new), shape.size);
        if size == 8 {
            // The most common ones: numbers, texts and lists
            order.enumerate().for_each(|(at, i)| to.cast::<u64>().add(at).write(from.cast::<u64>().add(i).read()));
        } else {
            order.enumerate().for_each(|(at, i)| std::ptr::copy_nonoverlapping(from.add(i * size), to.add(at * size), size));
        }
        for at in &shape.ptrs {
            (0..n).for_each(|i| retain(to.add(i * size + at).cast::<*mut u8>().read()));
        }
        write(new, LEN, n as u64);
        Ok(new)
    }

    /// The components of an item, with references of their own
    ///
    /// # Safety
    /// The list has it, and this is the type of its items.
    pub unsafe fn item_words(&self, ty: u32, list: *mut u8, i: usize) -> Words {
        let heap = &self.run.heap;
        let words = words_at(heap.item(list, i), &heap.shape(list).parts);
        retain_words(self.run.parts(ty), &words);
        words
    }
}

fn block(words: &[u64], i: usize) -> *mut u8 {
    words[i] as *mut u8
}
unsafe fn first(list: *mut u8) -> *mut u8 {
    list.add(ITEMS as usize)
}
unsafe fn items<'a, T>(list: *mut u8) -> &'a mut [T] {
    std::slice::from_raw_parts_mut(first(list).cast(), len(list))
}
/// The type of the items, from the type of the list
fn item_type<'a>(rt: &'a Rt, list: u32) -> &'a Type {
    match &rt.run.entry(list).ty {
        Type::List(item) => item,
        other => other,
    }
}
/// The same list, for one more
unsafe fn same(list: *mut u8) -> Result<Words, Fault> {
    retain(list);
    Ok(vec![list as u64])
}

/// A list that grows. It is released when it is not finished.
pub struct Making<'h> {
    heap: &'h Heap,
    list: *mut u8,
    n: usize,
    room: usize,
}

impl<'h> Making<'h> {
    /// Of this kind of block
    pub fn new(heap: &'h Heap, kind: u32, room: usize) -> Result<Making<'h>, Fault> {
        Ok(Making { heap, list: heap.new_list(kind, room)?, n: 0, room })
    }
    pub fn len(&self) -> usize {
        self.n
    }
    /// The place of one more item. Who calls puts it there before anything else is done with the list.
    #[inline]
    pub fn place(&mut self, size: usize) -> Result<*mut u8, Fault> {
        if self.n == self.room {
            self.grow()?;
        }
        self.n += 1;
        // SAFETY: there is room for it, and `size` is the size of its items.
        unsafe { Ok(first(self.list).add((self.n - 1) * size)) }
    }
    /// Adds a block, whose reference it takes, to a list of blocks.
    #[inline]
    pub fn push(&mut self, p: *mut u8) -> Result<(), Fault> {
        match self.place(8) {
            // SAFETY: a place for a pointer
            Ok(at) => unsafe { at.cast::<*mut u8>().write(p) },
            Err(error) => {
                // SAFETY: nobody else has it.
                unsafe { self.heap.release(p) };
                return Err(error);
            }
        }
        Ok(())
    }
    #[cold]
    fn grow(&mut self) -> Result<(), Fault> {
        // SAFETY: a list of our own with this many items. When there is no memory it is gone.
        unsafe {
            write(self.list, LEN, self.n as u64);
            let old = std::mem::replace(&mut self.list, std::ptr::null_mut());
            self.list = self.heap.own_list(old, 1)?.0;
            self.room = read::<u64>(self.list, tanda_ir::ROOM) as usize;
        }
        Ok(())
    }
    pub fn finish(mut self) -> *mut u8 {
        // SAFETY: all of them were put there.
        unsafe { write(self.list, LEN, self.n as u64) };
        std::mem::replace(&mut self.list, std::ptr::null_mut())
    }
}

impl Drop for Making<'_> {
    fn drop(&mut self) {
        if !self.list.is_null() {
            // SAFETY: as above.
            unsafe {
                write(self.list, LEN, self.n as u64);
                self.heap.release(self.list);
            }
        }
    }
}

// Comparing

/// How one component is compared
#[derive(Debug, Clone, Copy, PartialEq)]
enum Look {
    Int,
    Bool,
    Tag,
    Float,
    Text,
    /// Whether a value is there: its pointer is not null.
    There,
}

/// Compares two values as they lie in memory, one component after the other. This is possible for numbers, texts, tuples, records, and
/// options of these, and gives what `==` and `compare` of `crates/std` say. All other types are compared there.
pub struct Looks(Vec<(Look, usize)>);

impl Runtime<'_> {
    pub fn looks(&self, ty: u32) -> Option<Looks> {
        let entry = self.entry(ty);
        if entry.boxed.is_some() {
            return None;
        }
        let mut found = vec![];
        self.look_at(ty, 0, &mut found)?;
        let parts = &self.heap.shapes[entry.layout as usize].parts;
        Some(Looks(found.into_iter().map(|(look, i)| (look, parts[i].at as usize)).collect()))
    }

    /// `from` is the position of its first component.
    fn look_at(&self, ty: u32, from: usize, out: &mut Vec<(Look, usize)>) -> Option<()> {
        let entry = self.entry(ty);
        if entry.boxed.is_some() {
            return None;
        }
        match (&entry.form, &entry.ty) {
            (Form::Unit, _) => {}
            (Form::One, Type::Int) => out.push((Look::Int, from)),
            (Form::One, Type::Bool) => out.push((Look::Bool, from)),
            (Form::One, Type::Float) => out.push((Look::Float, from)),
            (Form::One, Type::Str | Type::Bytes) => out.push((Look::Text, from)),
            (Form::Group(ids), _) => {
                let mut at = from;
                for id in ids {
                    self.look_at(*id, at, out)?;
                    at += self.width(*id);
                }
            }
            // None comes first, and all of its components are 0, so they are equal in two of them.
            (Form::Plain { inside, sign }, Type::Option(_)) => {
                out.push((Look::There, from + *sign as usize));
                self.look_at(*inside, from, out)?;
            }
            (Form::Tagged(variants), Type::Option(_)) => {
                let some = &variants[1];
                if !some.places.iter().zip(1..).all(|(at, i)| *at == i) {
                    return None;
                }
                out.push((Look::Tag, from));
                self.look_at(some.fields[0], from + 1, out)?;
            }
            (Form::Tagged(variants), Type::Enum(_)) if variants.iter().all(|v| v.fields.is_empty()) => out.push((Look::Tag, from)),
            _ => return None,
        }
        Some(())
    }
}

/// The bits of a Float as a number that has the order of `total_cmp`. Doing it twice gives the bits again.
fn in_order(bits: i64) -> i64 {
    bits ^ ((bits >> 63) as u64 >> 1) as i64
}

/// The first bytes of a text as a number, so that most texts are told apart without going there
fn start_of(text: &[u8]) -> u64 {
    let mut all = [0; 8];
    let n = text.len().min(8);
    all[..n].copy_from_slice(&text[..n]);
    u64::from_be_bytes(all)
}

/// Null is an empty text here: both sides have it, because what came before was equal.
unsafe fn text_at<'a>(at: *const u8) -> &'a [u8] {
    let p = at.cast::<*mut u8>().read();
    if p.is_null() {
        &[]
    } else {
        bytes(p)
    }
}

unsafe fn get<T: Copy>(at: *const u8) -> T {
    at.cast::<T>().read()
}

impl Looks {
    /// # Safety
    /// Both are values of this type.
    pub unsafe fn order(&self, a: *const u8, b: *const u8) -> Ordering {
        for (look, at) in &self.0 {
            let (a, b) = (a.add(*at), b.add(*at));
            let order = match look {
                Look::Int => get::<i64>(a).cmp(&get(b)),
                Look::Bool => a.read().cmp(&b.read()),
                Look::Tag => get::<u32>(a).cmp(&get(b)),
                Look::Float => {
                    let (x, y) = (get::<f64>(a), get::<f64>(b));
                    match (x.is_nan(), y.is_nan()) {
                        (false, false) => x.total_cmp(&y),
                        (a, b) => a.cmp(&b),
                    }
                }
                Look::Text => text_at(a).cmp(text_at(b)),
                Look::There => (get::<u64>(a) != 0).cmp(&(get::<u64>(b) != 0)),
            };
            if order.is_ne() {
                return order;
            }
        }
        Ordering::Equal
    }

    /// # Safety
    /// As above
    pub unsafe fn equal(&self, a: *const u8, b: *const u8) -> bool {
        self.0.iter().all(|(look, at)| {
            let (a, b) = (a.add(*at), b.add(*at));
            match look {
                Look::Int => get::<i64>(a) == get::<i64>(b),
                Look::Bool => a.read() == b.read(),
                Look::Tag => get::<u32>(a) == get::<u32>(b),
                Look::Float => get::<f64>(a) == get::<f64>(b),
                Look::Text => text_at(a) == text_at(b),
                Look::There => (get::<u64>(a) != 0) == (get::<u64>(b) != 0),
            }
        })
    }

    /// Equal values give the same.
    unsafe fn feed(&self, a: *const u8, state: &mut impl Hasher) {
        for (look, at) in &self.0 {
            let a = a.add(*at);
            match look {
                Look::Int => state.write_u64(get(a)),
                Look::Bool => state.write_u8(a.read()),
                Look::Tag => state.write_u32(get(a)),
                // -0.0 equals 0.0.
                Look::Float => state.write_u64((get::<f64>(a) + 0.0).to_bits()),
                Look::Text => text_at(a).hash(state),
                Look::There => state.write_u8(u8::from(get::<u64>(a) != 0)),
            }
        }
    }

    /// A number with the order of the first component
    unsafe fn start(&self, a: *const u8) -> u64 {
        let Some((look, at)) = self.0.first() else { return 0 };
        let a = a.add(*at);
        let signed = |x: i64| x as u64 ^ 1 << 63;
        match look {
            Look::Int => signed(get(a)),
            Look::Bool => u64::from(a.read()),
            Look::Tag => u64::from(get::<u32>(a)),
            Look::Float => {
                let x = get::<f64>(a);
                if x.is_nan() {
                    u64::MAX
                } else {
                    signed(in_order(x.to_bits() as i64))
                }
            }
            Look::Text => start_of(text_at(a)),
            Look::There => u64::from(get::<u64>(a) != 0),
        }
    }

    /// Whether `start` says everything
    fn starts_only(&self) -> bool {
        matches!(self.0[..], [] | [(Look::Int | Look::Bool | Look::Tag | Look::Float, _)])
    }

    /// The positions of these items in their order. Equal ones stay as they are.
    ///
    /// # Safety
    /// The list has items of this type.
    pub unsafe fn sorted(&self, heap: &Heap, list: *mut u8) -> Vec<u32> {
        let (from, size) = (first(list), heap.shape(list).size);
        let at = |i: u32| from.add(i as usize * size).cast_const();
        let mut all: Vec<(u64, u32)> = (0..len(list) as u32).map(|i| (self.start(at(i)), i)).collect();
        if self.starts_only() {
            all.sort_unstable();
        } else {
            all.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| self.order(at(a.1), at(b.1))).then(a.1.cmp(&b.1)));
        }
        all.into_iter().map(|(_, i)| i).collect()
    }

    /// The position of the first of the smallest or largest items
    ///
    /// # Safety
    /// As above
    pub unsafe fn best(&self, heap: &Heap, list: *mut u8, wanted: Ordering) -> Option<usize> {
        let (from, size) = (first(list), heap.shape(list).size);
        (0..len(list)).reduce(|best, i| if self.order(from.add(i * size), from.add(best * size)) == wanted { i } else { best })
    }
}

/// The fast one that maps have too, with a new start
fn hasher() -> impl BuildHasher {
    Seen::<()>::default().hasher().clone()
}

struct Item<'l> {
    at: *const u8,
    looks: &'l Looks,
}

// SAFETY of these: an item stays where it is while somebody asks for it, because its list is borrowed.
impl PartialEq for Item<'_> {
    fn eq(&self, other: &Self) -> bool {
        unsafe { self.looks.equal(self.at, other.at) }
    }
}
impl Eq for Item<'_> {}
impl Hash for Item<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        unsafe { self.looks.feed(self.at, state) }
    }
}

// What the builtins do

fn whole(x: u64) -> Done {
    Some(Ok(vec![x]))
}

/// The position of the first item that equals the second argument
unsafe fn position(rt: &Rt, call: &Call, words: &[u64]) -> Option<Option<usize>> {
    let (list, ty) = (block(words, 0), call.args[1]);
    if len(list) == 0 {
        return Some(None);
    }
    Some(match &rt.run.entry(ty).ty {
        Type::Int => {
            let (all, wanted) = (items::<i64>(list), words[1] as i64);
            // Eight at a time, without a branch for each
            let far =
                all.as_chunks::<8>().0.iter().take_while(|part| !part.iter().fold(false, |found, x| found | (*x == wanted))).count() * 8;
            all[far..].iter().position(|x| *x == wanted).map(|i| far + i)
        }
        Type::Str | Type::Bytes => {
            let wanted = bytes(block(words, 1));
            items::<*mut u8>(list).iter().position(|p| bytes(*p) == wanted)
        }
        _ => {
            let looks = rt.run.looks(ty)?;
            let shape = rt.run.heap.shape(list);
            let mut wanted = [0u64; MOST_PARTS];
            store_at(wanted.as_mut_ptr().cast(), &shape.parts, &words[1..]);
            (0..len(list)).position(|i| looks.equal(first(list).add(i * shape.size), wanted.as_ptr().cast()))
        }
    })
}

unsafe fn contains(rt: &Rt, call: &Call, _: &[Type], words: &[u64]) -> Done {
    whole(u64::from(position(rt, call, words)?.is_some()))
}

unsafe fn index_of(rt: &Rt, call: &Call, _: &[Type], words: &[u64]) -> Done {
    Some(match position(rt, call, words)? {
        Some(i) => rt.run.close(call.result, 1, vec![i as u64]),
        None => rt.run.close(call.result, 0, vec![]),
    })
}

unsafe fn sum(rt: &Rt, call: &Call, _: &[Type], words: &[u64]) -> Done {
    let list = block(words, 0);
    match item_type(rt, call.args[0]) {
        Type::Int => match items::<i64>(list).iter().try_fold(0i64, |sum, x| sum.checked_add(*x)) {
            Some(sum) => whole(sum as u64),
            None => Some(Err(error("R001", "the sum does not fit in Int"))),
        },
        Type::Float => whole(items::<f64>(list).iter().fold(0.0, |sum, x| sum + x).to_bits()),
        _ => None,
    }
}

unsafe fn best(rt: &Rt, call: &Call, words: &[u64], wanted: Ordering) -> Done {
    let (run, list) = (rt.run, block(words, 0));
    let some = |words| Some(run.close(call.result, 1, words));
    if len(list) == 0 {
        return Some(run.close(call.result, 0, vec![]));
    }
    if let Type::Int = item_type(rt, call.args[0]) {
        let all = items::<i64>(list).iter();
        let best = if wanted == Ordering::Less { all.min() } else { all.max() };
        return some(vec![best.map_or(0, |x| *x as u64)]);
    }
    let ty = run.item(call.args[0]);
    let i = run.looks(ty)?.best(&run.heap, list, wanted)?;
    some(rt.item_words(ty, list, i))
}

/// Equal ones keep their order, where anybody could see it.
unsafe fn sort(rt: &Rt, call: &Call, _: &[Type], words: &[u64]) -> Done {
    let (run, list) = (rt.run, block(words, 0));
    let n = len(list);
    if n < 2 {
        return Some(same(list));
    }
    let copy = || run.heap.part(list, 0, n, 0);
    let new = match item_type(rt, call.args[0]) {
        Type::Int => copy().inspect(|new| items::<i64>(*new).sort_unstable()),
        Type::Float => copy().inspect(|new| {
            let all = items::<i64>(*new);
            // Put NaN values at the end (their sign bit carries no meaning), then sort the rest as ordered integers.
            let mut end = all.len();
            let mut i = 0;
            while i < end {
                if f64::from_bits(all[i] as u64).is_nan() {
                    end -= 1;
                    all.swap(i, end);
                } else {
                    i += 1;
                }
            }
            let finite = &mut all[..end];
            finite.iter_mut().for_each(|x| *x = in_order(*x));
            finite.sort_unstable();
            finite.iter_mut().for_each(|x| *x = in_order(*x));
        }),
        _ => {
            let order = run.looks(run.item(call.args[0]))?.sorted(&run.heap, list);
            rt.picked(list, order.into_iter().map(|i| i as usize))
        }
    };
    rt.hurry(n / 8);
    Some(new.map(|new| vec![new as u64]))
}

unsafe fn unique(rt: &Rt, call: &Call, _: &[Type], words: &[u64]) -> Done {
    let (run, list) = (rt.run, block(words, 0));
    let n = len(list);
    if n < 2 {
        return Some(same(list));
    }
    let mut kept: Vec<u32> = vec![];
    if let Type::Int = item_type(rt, call.args[0]) {
        let mut seen = HashSet::with_hasher(hasher());
        kept.extend((0..).zip(items::<i64>(list)).filter(|(_, x)| seen.insert(**x)).map(|(i, _)| i));
    } else {
        let looks = run.looks(run.item(call.args[0]))?;
        let mut seen = HashSet::with_hasher(hasher());
        let (from, size) = (first(list), run.heap.shape(list).size);
        // NaN is not equal to itself, so there is nothing to look up.
        let float = looks.0 == [(Look::Float, 0)];
        for i in 0..n {
            let at = from.add(i * size).cast_const();
            if (float && at.cast::<f64>().read().is_nan()) || seen.insert(Item { at, looks: &looks }) {
                kept.push(i as u32);
            }
        }
    }
    rt.hurry(n / 8);
    if kept.len() == n {
        return Some(same(list));
    }
    Some(rt.picked(list, kept.into_iter().map(|i| i as usize)).map(|new| vec![new as u64]))
}

unsafe fn rev(rt: &Rt, _: &Call, _: &[Type], words: &[u64]) -> Done {
    let list = block(words, 0);
    Some(match len(list) {
        0 | 1 => same(list),
        n => rt.picked(list, (0..n).rev()).map(|new| vec![new as u64]),
    })
}

unsafe fn part(rt: &Rt, _: &Call, words: &[u64], cut: fn(usize, usize) -> (usize, usize)) -> Done {
    let (list, n) = (block(words, 0), words[1] as i64);
    let Ok(n) = usize::try_from(n) else { return Some(Err(error("R002", format!("{n} is negative")))) };
    let (from, to) = cut(len(list), n);
    if to - from == len(list) {
        return Some(same(list));
    }
    Some(rt.run.heap.part(list, from, to - from, 0).map(|new| vec![new as u64]))
}

unsafe fn flatten(rt: &Rt, call: &Call, _: &[Type], words: &[u64]) -> Done {
    let (heap, lists) = (&rt.run.heap, items::<*mut u8>(block(words, 0)));
    let all = lists.iter().map(|list| len(*list)).sum::<usize>();
    if all > MAX_ITEMS {
        return Some(Err(too_large(MAX_ITEMS)));
    }
    if let Err(error) = rt.few_enough(all) {
        return Some(Err(error));
    }
    Some(heap.new_list(rt.run.entry(call.result).block?, all).map(|new| {
        lists.iter().for_each(|list| heap.extend(new, *list));
        vec![new as u64]
    }))
}

unsafe fn chunks(rt: &Rt, call: &Call, _: &[Type], words: &[u64]) -> Done {
    let (heap, list, n) = (&rt.run.heap, block(words, 0), words[1] as i64);
    if n < 1 {
        return Some(Err(error("R002", format!("chunks of {n}: the size has to be at least 1"))));
    }
    let (all, n) = (len(list), usize::try_from(n).unwrap_or(usize::MAX));
    let kind = rt.run.entry(call.result).block?;
    let make = || -> Result<Words, Fault> {
        let mut out = Making::new(heap, kind, all.div_ceil(n))?;
        let mut from = 0;
        while from < all {
            out.push(heap.part(list, from, n.min(all - from), 0)?)?;
            from += n.min(all - from);
        }
        Ok(vec![out.finish() as u64])
    };
    Some(make())
}

unsafe fn enumerate(rt: &Rt, call: &Call, _: &[Type], words: &[u64]) -> Done {
    let list = block(words, 0);
    pairs(rt, call, len(list), &[None, Some(list)])
}

unsafe fn zip(rt: &Rt, call: &Call, _: &[Type], words: &[u64]) -> Done {
    let (a, b) = (block(words, 0), block(words, 1));
    pairs(rt, call, len(a).min(len(b)), &[Some(a), Some(b)])
}

/// Tuples whose parts are items of these lists, or the position
unsafe fn pairs(rt: &Rt, call: &Call, n: usize, from: &[Option<*mut u8>]) -> Done {
    let (run, heap) = (rt.run, &rt.run.heap);
    let item = run.entry(run.item(call.result));
    if item.boxed.is_some() {
        return None;
    }
    let new = match heap.new_list(run.entry(call.result).block?, n) {
        Ok(new) => new,
        Err(error) => return Some(Err(error)),
    };
    let to = heap.shape(new);
    let mut parts = to.parts.iter();
    for list in from {
        let Some(list) = list else {
            let at = parts.next()?.at as usize;
            (0..n).for_each(|i| first(new).add(i * to.size + at).cast::<u64>().write(i as u64));
            continue;
        };
        let shape = heap.shape(*list);
        // A tuple has the components of its parts, one after the other.
        for (part, place) in shape.parts.iter().zip(&mut parts) {
            for i in 0..n {
                let word = load(first(*list).add(i * shape.size + part.at as usize), part.mem);
                if part.mem == Mem::Ptr {
                    retain(word as *mut u8);
                }
                crate::heap::store(first(new).add(i * to.size + place.at as usize), place.mem, word);
            }
        }
    }
    write(new, LEN, n as u64);
    Some(Ok(vec![new as u64]))
}

unsafe fn join(rt: &Rt, _: &Call, _: &[Type], words: &[u64]) -> Done {
    let (parts, between) = (items::<*mut u8>(block(words, 0)), block(words, 1));
    let gaps = parts.len().saturating_sub(1);
    let all = parts.iter().map(|p| len(*p)).fold(len(between).saturating_mul(gaps), usize::saturating_add);
    if all > MAX_BYTES {
        return Some(Err(error("R009", format!("the result is larger than {} MB", MAX_BYTES >> 20))));
    }
    if let Err(error) = rt.short_enough(all) {
        return Some(Err(error));
    }
    // One part that is everything needs no copy, and a text of one byte is there already.
    if let Some(whole) = parts.iter().find(|p| len(**p) == all) {
        return Some(same(*whole));
    }
    if all < 2 {
        let some = if len(between) == all { between } else { return None };
        return Some(same(some));
    }
    let new = match rt.run.heap.text_with(&[], all) {
        Ok(new) => new,
        Err(error) => return Some(Err(error)),
    };
    let mut to = first(new);
    let mut marks = ascii(between) || gaps == 0;
    let mut put = |p: *mut u8| {
        std::ptr::copy_nonoverlapping(first(p), to, len(p));
        to = to.add(len(p));
    };
    for (i, part) in parts.iter().enumerate() {
        if i > 0 && len(between) > 0 {
            put(between);
        }
        marks &= ascii(*part);
        put(*part);
    }
    write(new, LEN, all as u64);
    write(new, 12, if marks { ASCII } else { 0 });
    rt.hurry(gaps / 32);
    Some(Ok(vec![new as u64]))
}

// Texts that become lists

/// A list of these parts of a text
unsafe fn texts<'t>(rt: &Rt, call: &Call, mut parts: impl Iterator<Item = &'t [u8]>) -> Done {
    let (heap, most) = (&rt.run.heap, rt.run.limits.items.min(MAX_ITEMS));
    let kind = rt.run.entry(call.result).block?;
    let make = || -> Result<Words, Fault> {
        let mut out = Making::new(heap, kind, parts.size_hint().0.min(most))?;
        while let Some(part) = parts.next() {
            if out.len() == most {
                // Which of the two limits it is
                let more = parts.take(MAX_ITEMS).count();
                return Err(too_large(if most + 1 + more > MAX_ITEMS { MAX_ITEMS } else { most }));
            }
            out.push(heap.new_text(part)?)?;
        }
        rt.hurry(out.len() / 32);
        Ok(vec![out.finish() as u64])
    };
    Some(make())
}

unsafe fn words_(rt: &Rt, call: &Call, _: &[Type], words: &[u64]) -> Done {
    let p = block(words, 0);
    if ascii(p) {
        // The white space of `char::is_whitespace` below 128
        let parts = bytes(p).split(|b| matches!(b, b' ' | 9..=13));
        return texts(rt, call, parts.filter(|part| !part.is_empty()));
    }
    texts(rt, call, text(p).split_whitespace().map(str::as_bytes))
}

unsafe fn chars(rt: &Rt, call: &Call, _: &[Type], words: &[u64]) -> Done {
    let p = block(words, 0);
    if ascii(p) {
        return texts(rt, call, bytes(p).as_chunks::<1>().0.iter().map(|c| c.as_slice()));
    }
    let text = text(p);
    let ends = text.char_indices().map(|(i, c)| &text.as_bytes()[i..i + c.len_utf8()]);
    texts(rt, call, ends)
}

unsafe fn split(rt: &Rt, call: &Call, _: &[Type], words: &[u64]) -> Done {
    let (whole, by) = (text(block(words, 0)), text(block(words, 1)));
    match by.as_bytes() {
        [] => Some(Err(error("R004", "the separator is empty; chars() gives the characters"))),
        [b @ 0..128] => texts(rt, call, whole.split(char::from(*b)).map(str::as_bytes)),
        _ => texts(rt, call, whole.split(by).map(str::as_bytes)),
    }
}
