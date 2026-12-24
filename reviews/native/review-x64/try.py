#!/usr/bin/env python3
"""try.py FOLDER WHAT: changes a throw-away COPY of the sources (never the worktree), to measure what an idea would bring.
show: an Int becomes a text without a Value in between.   texts: parts of a text are copied once, a text is freed at once.   joins: list.join reads the blocks.
lists: lists of free blocks by size, instead of the allocator of the system.   maps: a map with keys of text is read and set without copies of the key."""
import sys, pathlib
root = pathlib.Path(sys.argv[1]); assert "x64work" in str(root.resolve())
def change(file, old, new):
    p = root / file; t = p.read_text(); assert t.count(old) == 1, (file, old, t.count(old)); p.write_text(t.replace(old, new))
if "show" in sys.argv[2:]:
    change("crates/rt/src/table.rs", "    let [value] = values(rt, ty, 0);\n    let shown = tanda_std::text(&value);", """    if rt.run.entry(ty as u32).ty == Type::Int {
        let (mut out, mut at) = ([0u8; 20], 20);
        let n = rt.area(1)[0] as i64;
        let mut left = n.unsigned_abs();
        loop {
            at -= 1;
            out[at] = b'0' + (left % 10) as u8;
            left /= 10;
            if left == 0 { break; }
        }
        if n < 0 {
            at -= 1;
            out[at] = b'-';
        }
        rt.hurry(0);
        return rt.run.heap.new_text(&out[at..]);
    }
    let [value] = values(rt, ty, 0);
    let shown = tanda_std::text(&value);""")
if "maps" in sys.argv[2:]:
    change("crates/rt/Cargo.toml", "[dependencies]\n", "[dependencies]\nindexmap.workspace = true\n")
    change("crates/rt/src/call.rs", "type Words = Vec<u64>;", """type Words = Vec<u64>;

/// A key of text that is only looked for
struct Look<'a>(&'a str);
impl std::hash::Hash for Look<'_> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (2u8, self.0).hash(state)
    }
}
impl indexmap::Equivalent<Key> for Look<'_> {
    fn equivalent(&self, key: &Key) -> bool {
        matches!(&key.0, Value::Str(s) if **s == *self.0)
    }
}""")
    change("crates/rt/src/call.rs", "        let words = self.area(self.width_of(call)).to_vec();\n        let result", """        if let (What::Index | What::Builtin(..), [map, key]) = (&call.what, &call.args[..]) {
            let get = self.run.calls[id as usize].name == "map.get";
            if (get || matches!(call.what, What::Index)) && matches!(self.run.entry(*map).ty, Type::Map(..)) && self.run.entry(*key).ty == Type::Str {
                let words = self.area(2);
                let (map, key) = unsafe { (value_of(words[0] as *mut u8), Look(text(words[1] as *mut u8))) };
                if let Value::Map(map) = map {
                    match map.get(&key) {
                        Some(Value::Int(n)) if get => return Ok(vec![1, *n as u64]),
                        Some(Value::Int(n)) => return Ok(vec![*n as u64]),
                        None if get => return unsafe { self.run.close(call.result, 0, vec![]) },
                        _ => {}
                    }
                }
            }
        }
        let words = self.area(self.width_of(call)).to_vec();
        let result""")
    change("crates/rt/src/call.rs", "        let call = self.call_of(id);\n        let mut root", """        let call = self.call_of(id);
        if let (What::Set(path, None), Some(place), [key, value]) = (&call.what, call.place, &call.args[..]) {
            if matches!(path[..], [Step::Index]) && matches!(self.run.entry(place).ty, Type::Map(..)) && self.run.entry(*key).ty == Type::Str && self.run.entry(*value).ty == Type::Int {
                let words = self.area(3);
                let (key, new) = (Look(unsafe { text(words[1] as *mut u8) }), Value::Int(words[2] as i64));
                if let Ok(p) = unsafe { self.run.heap.own_box(words[0] as *mut u8) } {
                    let mut cost = 0;
                    if let Value::Map(map) = unsafe { &mut *value_at(p) } {
                        let map = value::entries(map, &mut cost);
                        match map.get_mut(&key) {
                            Some(place) => *place = new,
                            None => drop(map.insert(Key(Value::Str(key.0.into())), new)),
                        }
                        self.hurry(cost);
                        let fits = self.few_enough(map.len());
                        return (vec![p as u64], fits.map(|()| vec![]));
                    }
                }
            }
        }
        let mut root""")

if "texts" in sys.argv[2:]:
    change("crates/rt/src/heap.rs", "    /// Adds at the end of a text, in place", """    /// The parts one after the other, in a new text of this size
    pub unsafe fn text_of(&self, parts: &[u64], between: &[u8], all: usize) -> Result<*mut u8, Fault> {
        let p = self.block(self.text, ITEMS as usize + all)?;
        let (mut flags, mut at) = (if between.is_ascii() { ASCII } else { 0 }, p.add(ITEMS as usize));
        for (i, part) in parts.iter().enumerate() {
            if i > 0 {
                copy_nonoverlapping(between.as_ptr(), at, between.len());
                at = at.add(between.len());
            }
            let part = *part as *mut u8;
            copy_nonoverlapping(part.add(ITEMS as usize), at, len(part));
            at = at.add(len(part));
            flags &= read::<u32>(part, 12);
        }
        write(p, 12, flags);
        write(p, LEN, all as u64);
        write(p, ROOM, all as u64);
        Ok(p)
    }

    /// Adds at the end of a text, in place""")
    change("crates/rt/src/heap.rs", "        write(p, 0, self.waiting.get());\n", """        if self.kind(p) == BlockKind::Text {
            return self.memory.free(p, ITEMS as usize + room(p));
        }
        write(p, 0, self.waiting.get());
""")
    change("crates/rt/src/table.rs", "        let parts = rt.area(n as usize).to_vec();", "        let parts = rt.area(n as usize);")
    change("crates/rt/src/table.rs", """        let mut out = rt.scratch();
        parts.iter().for_each(|p| out.push_str(unsafe { text(ptr(*p)) }));
        let new = rt.run.heap.new_text(out.as_bytes());
        rt.put_scratch(out);
        new.map(good)""", """        unsafe { rt.run.heap.text_of(parts, &[], all) }.map(good)""")
if "joins" in sys.argv[2:]:
    change("crates/rt/src/call.rs", "        Some(match name {\n", """        if name == "list.join" {
            let (list, between) = (first(), bytes(words[1] as *mut u8));
            let parts = std::slice::from_raw_parts(run.heap.item(list, 0).cast::<u64>(), len(list));
            let all = parts.iter().map(|p| len(*p as *mut u8)).sum::<usize>() + between.len() * parts.len().saturating_sub(1);
            return Some(run.heap.text_of(parts, between, all).map(|p| vec![p as u64]));
        }
        Some(match name {
""")
if "lists" in sys.argv[2:]:
    change("crates/rt/src/memory.rs", "    bytes: Cell<usize>,\n    #[cfg", "    bytes: Cell<usize>,\n    free: [Cell<*mut u8>; 17],\n    #[cfg")
    change("crates/rt/src/memory.rs", "#[derive(Default)]\npub struct Memory {", """impl Default for Memory {
    fn default() -> Memory {
        Memory { blocks: Cell::new(0), bytes: Cell::new(0), free: std::array::from_fn(|_| Cell::new(std::ptr::null_mut())) }
    }
}
pub struct Memory {""")
    change("crates/rt/src/memory.rs", "        let Some(layout) = layout(size) else { return std::ptr::null_mut() };\n", """        if size <= 256 {
            self.blocks.set(self.blocks.get() + 1);
            self.bytes.set(self.bytes.get() + size);
            let class = size.div_ceil(16);
            let p = self.free[class].get();
            if !p.is_null() {
                self.free[class].set(unsafe { p.cast::<*mut u8>().read() });
                return p;
            }
            // A page at a time. An experiment: nothing goes back.
            let n = 65536 / (class * 16);
            let all = unsafe { alloc(Layout::from_size_align_unchecked(65536, 16)) };
            for i in 1..n {
                let next = if i + 1 < n { unsafe { all.add((i + 1) * class * 16) } } else { std::ptr::null_mut() };
                unsafe { all.add(i * class * 16).cast::<*mut u8>().write(next) };
            }
            self.free[class].set(if n > 1 { unsafe { all.add(class * 16) } } else { std::ptr::null_mut() });
            return all;
        }
        let Some(layout) = layout(size) else { return std::ptr::null_mut() };
""")
    change("crates/rt/src/memory.rs", "        let (Some(before), Some(_))", """        if old <= 256 || new <= 256 {
            let to = self.alloc(new);
            if !to.is_null() {
                std::ptr::copy_nonoverlapping(p, to, old.min(new));
                self.free(p, old);
            }
            return to;
        }
        let (Some(before), Some(_))""")
    change("crates/rt/src/memory.rs", "        if let Some(layout) = layout(size) {\n            dealloc(p, layout);", """        if size <= 256 {
            let class = size.div_ceil(16);
            p.cast::<*mut u8>().write(self.free[class].get());
            self.free[class].set(p);
            return;
        }
        if let Some(layout) = layout(size) {
            dealloc(p, layout);""")
