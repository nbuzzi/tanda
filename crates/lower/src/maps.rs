//! Maps. The runtime finds the place of a value, and compiled code reads and writes it there. An address inside of a map is good until the map
//! changes, so it is used at once, or while the map belongs to who goes further into it.
use crate::Lower;
use tanda_core::hir::{Expr, ExprKind};
use tanda_core::{builtins, Type};
use tanda_ir::{map_entry, BlockKind, Kind, Mem, One, Op, Val, ENTRIES, LEN};

/// The most entries that `insert` makes, as in `crates/std`. Elsewhere only the limit counts.
const MOST: i64 = 10_000_000;

impl<'e> Lower<'e> {
    /// The layouts of the keys and of the values of a map
    pub fn halves(&mut self, id: u32) -> (u32, u32) {
        let block = self.block_of(id);
        match self.tables.types.blocks[block as usize] {
            BlockKind::Map(k, v) => (k, v),
            _ => {
                self.broken::<()>("a map without its block");
                (0, 0)
            }
        }
    }

    /// The function for the keys of this map: the one for Int, the one for Str, or the one for all others
    fn by_key(&self, id: u32, names: [&'static str; 3]) -> &'static str {
        match self.type_of(id) {
            Type::Map(k, _) if *k == Type::Int => names[0],
            Type::Map(k, _) if *k == Type::Str => names[1],
            _ => names[2],
        }
    }

    /// Whether the key is there, and where its value is
    pub fn find_key(&mut self, id: u32, map: Val, key: &[Val]) -> (Val, Val) {
        let name = self.by_key(id, ["map_int", "map_text", "map_find"]);
        let args = [&[map][..], key].concat();
        let out = self.rt(name, args, &[]);
        (out[0], out[1])
    }

    /// Where the value of a key is that has to be there
    pub fn at_key(&mut self, id: u32, map: Val, key: &[Val]) -> Val {
        let (found, at) = self.find_key(id, map, key);
        let bad = self.b.one(Op::One(One::Not, found), Kind::Bool);
        self.fail_when(bad, |me| {
            let args = [&[me.b.int(id as i64), map, me.site()][..], key].concat();
            me.fail("fail_key", args);
        });
        at
    }

    /// Where the value of a key is that is there after this. A new one has only zeros, which need no release.
    pub fn new_key(&mut self, id: u32, map: Val, key: &[Val], most: i64) -> Val {
        let name = self.by_key(id, ["map_put_int", "map_put_text", "map_put"]);
        let (most, site) = (self.b.int(most), self.site());
        let args = if name == "map_put" { [&[map, most, site][..], key].concat() } else { vec![map, key[0], most, site] };
        let out = self.rt(name, args, &[]);
        self.ok(out[0]);
        out[1]
    }

    /// The components of the value at this place. They still belong to the map.
    pub fn value_at(&mut self, id: u32, at: Val) -> Vec<Val> {
        let layout = self.halves(id).1;
        (0..self.tables.types.layouts[layout as usize].parts.len()).map(|i| self.load_part(layout, i, at, 0)).collect()
    }

    /// Puts a value there, which it takes, and gives back the one before.
    fn replace_at(&mut self, id: u32, at: Val, vals: &[Val]) {
        let layout = self.halves(id).1;
        let old = self.value_at(id, at);
        vals.iter().enumerate().for_each(|(i, v)| self.store_part(layout, i, at, 0, *v));
        self.release(&old);
    }

    /// `m[k]`, to read it as long as the map stays as it is
    pub fn look_in_map(&mut self, map: &'e Expr, key: &'e Expr, later: &[&'e Expr], avoid: Option<u32>) -> Option<Vec<Val>> {
        let after = [&[key], later].concat();
        let vals = self.look(map, &after, avoid)?;
        let key = self.look(key, &[], None)?;
        let id = self.id(&map.ty);
        let at = self.at_key(id, vals[0], &key);
        Some(self.value_at(id, at))
    }

    /// `m.insert(k, v)`. The value waits since `mark`, or belongs to somebody else.
    pub fn insert(&mut self, spot: &mut crate::place::Spot, key: &[Val], value: &[Val], mark: usize) {
        let map = self.own(spot, "block_own");
        let at = self.new_key(spot.ty, map, key, MOST);
        self.adopt(mark, value);
        self.replace_at(spot.ty, at, value);
    }

    /// `m.get(k)`
    pub fn get_key(&mut self, id: u32, map: Val, key: &[Val], out: u32) -> Option<Vec<Val>> {
        let (found, at) = self.find_key(id, map, key);
        let (yes, no) = (self.b.next(), self.b.next());
        self.b.branch(found, yes, no);
        let mut end = None;
        self.b.go_to(yes);
        let vals = self.value_at(id, at);
        self.retain(&vals);
        let some = self.variant(out, 1, vals);
        self.meet(&mut end, some);
        self.b.go_to(no);
        let none = self.variant(out, 0, vec![]);
        self.meet(&mut end, none);
        self.met(end)
    }

    /// `m.get(k).or(other)` without an Option. None when it is something else. The outer None says that it is not that.
    pub fn get_or(&mut self, name: &str, args: &'e [Expr]) -> Option<Option<Vec<Val>>> {
        let ("option.or", [Expr { kind: ExprKind::Builtin { id, change: None, args: inner, .. }, .. }, other]) = (name, args) else {
            return None;
        };
        let ("map.get", [map, key]) = (builtins::ALL[*id as usize].name, &inner[..]) else { return None };
        Some(self.get_or_other(map, key, other))
    }

    fn get_or_other(&mut self, map: &'e Expr, key: &'e Expr, other: &'e Expr) -> Option<Vec<Val>> {
        let mark = self.held.len();
        let vals = self.look(map, &[key, other], None)?;
        let key_vals = self.look(key, &[other], None)?;
        // Looking for the key costs nothing and cannot fail, so nobody sees that this runs before.
        let other = self.look(other, &[], None)?;
        let id = self.id(&map.ty);
        let (found, at) = self.find_key(id, vals[0], &key_vals);
        let (yes, no) = (self.b.next(), self.b.next());
        self.b.branch(found, yes, no);
        let waits = self.held[mark..].to_vec();
        let mut end = None;
        for (block, there) in [(yes, true), (no, false)] {
            self.held.truncate(mark);
            self.held.extend(&waits);
            self.b.go_to(block);
            let new = if there { self.value_at(id, at) } else { other.clone() };
            self.take_out(mark, &new);
            self.meet(&mut end, new);
        }
        self.met(end)
    }

    /// `{k: v}`
    pub fn map(&mut self, ty: &Type, pairs: &'e [(Expr, Expr)]) -> Option<Vec<Val>> {
        let before = self.held.len();
        let id = self.id(ty);
        let block = self.block_of(id);
        let args = vec![self.b.int(block as i64), self.b.int(pairs.len() as i64)];
        let map = self.rt("map_new", args, &[])[0];
        self.hold(&[map]);
        for (k, v) in pairs {
            let mark = self.held.len();
            let key = self.look(k, &[v], None)?;
            let value = self.look(v, &[], None)?;
            let at = self.new_key(id, map, &key, i64::MAX);
            self.adopt(mark, &value);
            self.replace_at(id, at, &value);
            self.give_back(mark);
        }
        self.forget(before);
        Some(vec![map])
    }

    /// The key and the value of an entry that is there, which still belong to the map
    pub fn entry_of(&mut self, id: u32, map: Val, at: Val) -> Vec<Val> {
        let sides = self.halves(id);
        let [k, v] = [sides.0, sides.1].map(|l| self.tables.types.layouts[l as usize].clone());
        let (from, size) = map_entry(&k, &v);
        let entries = self.b.load(Mem::Addr, map, ENTRIES);
        let entry = self.b.one(Op::Item { base: entries, index: at, size, more: 0 }, Kind::Addr);
        let mut all: Vec<Val> = (0..k.parts.len()).map(|i| self.load_part(sides.0, i, entry, 0)).collect();
        all.extend((0..v.parts.len()).map(|i| self.load_part(sides.1, i, entry, from)).collect::<Vec<_>>());
        all
    }

    pub fn entries(&mut self, map: Val) -> Val {
        self.b.load(Mem::Int, map, LEN)
    }
}
