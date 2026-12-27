//! Random modules that are hard for a code generator: many values alive at once, all kinds of parameters and results, loops, rare
//! blocks, blocks in any order. They keep every promise of docs/ir.md, count their references right, and always end.
use tanda_ir::*;

pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^ (x >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    /// Once in `n` times
    pub fn once_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
    pub fn int(&mut self) -> i64 {
        const SPECIAL: [i64; 18] = [
            0,
            1,
            -1,
            2,
            7,
            63,
            64,
            127,
            128,
            -128,
            -129,
            i32::MAX as i64,
            i32::MIN as i64,
            i32::MAX as i64 + 1,
            i32::MIN as i64 - 1,
            u32::MAX as i64,
            i64::MAX,
            i64::MIN,
        ];
        match self.below(4) {
            0 => SPECIAL[self.below(SPECIAL.len())],
            1 => self.next() as i64,
            _ => self.below(200) as i64 - 100,
        }
    }
    pub fn float(&mut self) -> f64 {
        const SPECIAL: [f64; 10] = [0.0, -0.0, 1.0, -1.5, 1e300, -1e300, 5e-324, f64::INFINITY, f64::NEG_INFINITY, f64::NAN];
        match self.below(3) {
            0 => SPECIAL[self.below(SPECIAL.len())],
            1 => f64::from_bits(self.next()),
            _ => self.below(1000) as f64 / 8.0 - 50.0,
        }
    }
    fn scalar(&mut self) -> Kind {
        [Kind::Int, Kind::Int, Kind::Float, Kind::Bool][self.below(4)]
    }
    fn any(&mut self) -> Kind {
        [Kind::Int, Kind::Int, Kind::Int, Kind::Float, Kind::Float, Kind::Bool, Kind::Ptr][self.below(7)]
    }
}

// Blocks on the heap
const INTS: i64 = 1;
const BOX: i64 = 2;
const ROWS: i64 = 3;
/// How many items the lists have
const ITEMS_THERE: i64 = 4;

/// Parts of a box and of a row that can be read and written, and where the one ptr of a box is
const PARTS: [(Mem, i32); 5] = [(Mem::Int, 0), (Mem::Float, 8), (Mem::Tag, 24), (Mem::Bool, 28), (Mem::Int, 32)];
const PART_PTR: i32 = 16;

fn module_without_functions() -> Module {
    let part = |mem, at| PartAt { mem, at, nullable: mem == Mem::Ptr };
    let mut parts: Vec<PartAt> = PARTS.iter().map(|(mem, at)| part(*mem, *at as u32)).collect();
    let row = Layout { size: 40, parts: parts.clone() };
    parts.insert(2, part(Mem::Ptr, PART_PTR as u32));
    Module {
        layouts: vec![Layout { size: 8, parts: vec![part(Mem::Int, 0)] }, Layout { size: 40, parts }, row],
        blocks: vec![BlockKind::Text, BlockKind::List(0), BlockKind::Box(1), BlockKind::List(2)],
        statics: vec![Static::Text(0, b"one".to_vec()), Static::Text(0, "zw\u{f6}lf Zeichen".into())],
        funcs: Vec::new(),
        sites: Vec::new(),
        exports: Vec::new(),
    }
}

/// The later functions are called by the earlier ones, so nothing calls itself.
pub fn module(seed: u64) -> Module {
    let mut r = Random(seed);
    let mut m = module_without_functions();
    let count = 1 + r.below(4);
    let many = if r.once_in(3) { 18 } else { 6 };
    let mut signatures = Vec::new();
    for i in 0..count {
        let is_value = i > 0 && r.once_in(4);
        let mut params: Vec<Kind> = (0..r.below(many)).map(|_| r.any()).collect();
        if is_value {
            params.insert(0, Kind::Ptr);
        }
        let results: Vec<Kind> = [Kind::Int].into_iter().chain((0..r.below(many)).map(|_| r.any())).collect();
        signatures.push((params, results, is_value));
    }
    for at in 0..count {
        let most = if r.once_in(20) { 60 } else { 14 };
        let size = 2 + r.below(most);
        let mut w = Writer::new(&mut r, &signatures, at);
        w.body(size, 0);
        w.finish();
        let func = w.func;
        m.funcs.push(func);
    }
    m.exports = (0..count as u32).collect();
    m
}

struct Writer<'a> {
    r: &'a mut Random,
    signatures: &'a [(Vec<Kind>, Vec<Kind>, bool)],
    func: Func,
    at: usize,
    now: usize,
    /// Values that can be used here
    seen: Vec<Val>,
    /// References that this function has here, and has to release on each way out
    owned: Vec<Val>,
    /// Ptrs to a box, all others are leaves: only these are put into a box, so that no circle is made.
    boxes: Vec<Val>,
    lists: Vec<Val>,
    rows: Vec<Val>,
    /// Numbers that are a position in a list, for each place of `seen` where they stand
    indexes: Vec<Val>,
    loops: u32,
}

impl<'a> Writer<'a> {
    fn new(r: &'a mut Random, signatures: &'a [(Vec<Kind>, Vec<Kind>, bool)], at: usize) -> Writer<'a> {
        let (params, results, is_value) = &signatures[at];
        let func = Func { name: format!("f{at}"), params: params.clone(), results: results.clone(), kinds: Vec::new(), blocks: Vec::new() };
        let mut w = Writer {
            r,
            signatures,
            func,
            at,
            now: 0,
            seen: Vec::new(),
            owned: Vec::new(),
            boxes: Vec::new(),
            lists: Vec::new(),
            rows: Vec::new(),
            indexes: Vec::new(),
            loops: 0,
        };
        let params = w.params(params);
        w.owned = params.iter().copied().filter(|p| w.kind(*p) == Kind::Ptr).skip(usize::from(*is_value)).collect();
        w.block(params);
        w
    }

    fn kind(&self, v: Val) -> Kind {
        self.func.kinds[v as usize]
    }
    fn value(&mut self, kind: Kind) -> Val {
        self.func.kinds.push(kind);
        self.func.kinds.len() as u32 - 1
    }
    fn params(&mut self, kinds: &[Kind]) -> Vec<Val> {
        kinds.iter().map(|k| self.value(*k)).collect()
    }
    /// A new block that is written from now on. Its parameters can be used.
    fn block(&mut self, params: Vec<Val>) -> Block {
        self.seen.extend(&params);
        // Any block may be marked, whether that makes sense or not.
        let cold = self.r.once_in(8);
        self.func.blocks.push(Code { params, insts: Vec::new(), end: End::Trap, cold });
        self.now = self.func.blocks.len() - 1;
        self.now as u32
    }
    fn end(&mut self, end: End) -> usize {
        self.func.blocks[self.now].end = end;
        self.now
    }
    fn next(&self) -> Block {
        self.func.blocks.len() as u32
    }

    fn write(&mut self, op: Op, kinds: &[Kind]) -> Vec<Val> {
        let out = self.params(kinds);
        self.func.blocks[self.now].insts.push(Inst { op, out: out.clone() });
        out
    }
    /// One that can be used later on
    fn one(&mut self, op: Op, kind: Kind) -> Val {
        let v = self.write(op, &[kind])[0];
        if kind != Kind::Addr {
            self.seen.push(v);
        }
        v
    }
    fn int(&mut self, n: i64) -> Val {
        self.write(Op::Int(n), &[Kind::Int])[0]
    }

    /// Any value of a kind that is there, or a new constant
    fn get(&mut self, kind: Kind) -> Val {
        if !self.r.once_in(6) {
            for _ in 0..12 {
                // Old ones too, so that they stay alive for long
                let from = if self.r.once_in(3) { self.seen.len().saturating_sub(8) } else { 0 };
                if self.seen.len() > from {
                    let v = self.seen[from + self.r.below(self.seen.len() - from)];
                    if self.kind(v) == kind {
                        return v;
                    }
                }
            }
        }
        let op = match kind {
            Kind::Int => Op::Int(self.r.int()),
            Kind::Bool => Op::Bool(self.r.once_in(2)),
            Kind::Float => Op::Float(self.r.float().to_bits()),
            Kind::Ptr => match self.r.below(3) {
                0 => Op::Null,
                n => Op::Static(n as u32 - 1),
            },
            Kind::Addr => Op::Context,
        };
        self.write(op, &[kind])[0]
    }
    /// The same, with a reference of its own for who gets it
    fn give(&mut self, kind: Kind) -> Val {
        let v = self.get(kind);
        if kind == Kind::Ptr {
            self.write(Op::Retain(v), &[]);
        }
        v
    }
    fn give_all(&mut self, kinds: &[Kind]) -> Vec<Val> {
        kinds.iter().map(|k| self.give(*k)).collect()
    }
    fn release_from(&mut self, from: usize) {
        for i in (from..self.owned.len()).rev() {
            self.write(Op::Release(self.owned[i]), &[]);
        }
    }
    /// Leaves the function with an error: everything goes, and all other results are 0.
    fn fail(&mut self, status: Val) {
        self.release_from(0);
        let mut results = vec![status];
        for kind in self.func.results.clone().iter().skip(1) {
            let zero = match kind {
                Kind::Int => Op::Int(0),
                Kind::Bool => Op::Bool(false),
                Kind::Float => Op::Float(0),
                _ => Op::Null,
            };
            results.push(self.write(zero, &[*kind])[0]);
        }
        self.end(End::Ret(results));
    }

    fn finish(&mut self) {
        let kinds = self.func.results.clone();
        let mut results = vec![self.int(0)];
        for kind in &kinds[1..] {
            let v = self.give(*kind);
            results.push(v);
        }
        if self.r.once_in(2) {
            self.show(24);
        }
        self.release_from(0);
        self.end(End::Ret(results));
        // The first block stays. Where all others stand means nothing.
        let n = self.func.blocks.len();
        if n > 2 && !self.r.once_in(3) {
            let mut place: Vec<Block> = (0..n as Block).collect();
            for i in (2..n).rev() {
                let j = 1 + self.r.below(i);
                self.func.blocks.swap(i, j);
                place.swap(i, j);
            }
            // `place` has what stood where. Turned around it says where each one went.
            let mut went = vec![0; n];
            place.iter().enumerate().for_each(|(i, b)| went[*b as usize] = i as Block);
            for block in &mut self.func.blocks {
                match &mut block.end {
                    End::Jump(to) => to.block = went[to.block as usize],
                    End::Branch(_, a, b) => [a, b].into_iter().for_each(|to| to.block = went[to.block as usize]),
                    End::Switch(_, cases, other) => {
                        cases.iter_mut().map(|c| &mut c.1).chain([other]).for_each(|to| to.block = went[to.block as usize]);
                    }
                    End::Ret(_) | End::Trap => {}
                }
            }
        }
    }

    /// Writes down values where the test can see them, and so keeps many alive up to here.
    fn show(&mut self, most: usize) {
        let mut values: Vec<Val> = Vec::new();
        for _ in 0..self.r.below(most) {
            let kind = self.r.scalar();
            values.push(self.get(kind));
        }
        let args = [self.int(values.len() as i64), self.int(0)].into_iter().chain(values).collect();
        self.write(Op::Rt(abi::find("print").unwrap(), args), &[Kind::Int]);
    }

    fn body(&mut self, size: usize, depth: u32) {
        for _ in 0..size {
            match self.r.below(if depth < 3 { 40 } else { 28 }) {
                0..=9 => self.ints(),
                10..=16 => self.floats(),
                17..=20 => self.bools(),
                21..=23 => self.memory(),
                24 => self.blocks(),
                25 => self.references(),
                26 => self.many(),
                27 => self.limits(),
                28..=30 => self.either(size / 3, depth),
                31 => self.count(),
                32..=34 => self.turns(size / 3, depth),
                35 => self.choose(size / 5, depth),
                36 => self.runtime(),
                _ => self.call(),
            }
        }
    }

    fn ints(&mut self) {
        let (a, b) = (self.get(Kind::Int), self.get(Kind::Int));
        match self.r.below(12) {
            0..=4 => {
                let op = [IntOp::Add, IntOp::Sub, IntOp::Mul, IntOp::And, IntOp::Or, IntOp::Xor][self.r.below(6)];
                self.one(Op::Bin(op, a, b), Kind::Int);
            }
            5 | 6 => {
                let op = [IntOp::Shl, IntOp::Shr, IntOp::Sar][self.r.below(3)];
                let by = if self.r.once_in(2) {
                    let n = self.r.below(64) as i64;
                    self.int(n)
                } else {
                    let mask = self.int(63);
                    self.one(Op::Bin(IntOp::And, b, mask), Kind::Int)
                };
                self.one(Op::Bin(op, a, by), Kind::Int);
            }
            7 => {
                let op = [OverOp::Add, OverOp::Sub, OverOp::Mul][self.r.below(3)];
                let out = self.write(Op::Over(op, a, b), &[Kind::Int, Kind::Bool]);
                self.seen.extend(&out);
                if self.r.once_in(2) {
                    self.maybe_fail(out[1]);
                }
            }
            8 | 9 => {
                let op = if self.r.once_in(2) { IntOp::Div } else { IntOp::Rem };
                let (a, by) = if self.r.once_in(2) {
                    let n = self.r.int();
                    let one = self.int(1);
                    // The smallest number and -1 is the one that must not be.
                    let half = self.write(Op::Bin(IntOp::Sar, a, one), &[Kind::Int])[0];
                    (if n == -1 { half } else { a }, self.int(if n == 0 { 3 } else { n }))
                } else {
                    let (mask, one) = (self.int(0xffff), self.int(1));
                    let small = self.write(Op::Bin(IntOp::And, b, mask), &[Kind::Int])[0];
                    (a, self.write(Op::Bin(IntOp::Add, small, one), &[Kind::Int])[0])
                };
                self.one(Op::Bin(op, a, by), Kind::Int);
            }
            10 => {
                let f = self.get(Kind::Float);
                self.one(Op::One(One::Bits, f), Kind::Int);
            }
            _ => {
                let b = self.get(Kind::Bool);
                self.one(Op::One(One::Word, b), Kind::Int);
            }
        }
    }

    fn floats(&mut self) {
        let (a, b) = (self.get(Kind::Float), self.get(Kind::Float));
        match self.r.below(10) {
            0..=5 => {
                let op = [FloatOp::Add, FloatOp::Sub, FloatOp::Mul, FloatOp::Div][self.r.below(4)];
                self.one(Op::Float2(op, a, b), Kind::Float);
            }
            6 => {
                let op = [One::FloatNeg, One::FloatAbs, One::Sqrt][self.r.below(3)];
                self.one(Op::One(op, a), Kind::Float);
            }
            7 | 8 => {
                let i = self.get(Kind::Int);
                let op = if self.r.once_in(4) { One::Unbits } else { One::ToFloat };
                self.one(Op::One(op, i), Kind::Float);
            }
            _ => {
                // Only a Float that fits is made an Int.
                let size = self.write(Op::One(One::FloatAbs, a), &[Kind::Float])[0];
                let most = self.write(Op::Float(9e18f64.to_bits()), &[Kind::Float])[0];
                let fits = self.write(Op::FloatCmp(FloatCmp::Lt, size, most), &[Kind::Bool])[0];
                let zero = self.write(Op::Float(0), &[Kind::Float])[0];
                let x = self.write(Op::Select(fits, a, zero), &[Kind::Float])[0];
                self.one(Op::One(One::ToInt, x), Kind::Int);
            }
        }
    }

    fn condition(&mut self) -> Val {
        match self.r.below(5) {
            0 => self.get(Kind::Bool),
            1 if self.r.once_in(3) => {
                let by = [1, 2, -2, 4, 1 << 20, 1 << 31, i64::MIN, 6][self.r.below(8)];
                let (a, by, zero) = (self.get(Kind::Int), self.int(by), self.int(0));
                let rest = self.write(Op::Bin(IntOp::Rem, a, by), &[Kind::Int])[0];
                self.write(Op::Cmp(if self.r.0 & 1 == 0 { Cmp::Eq } else { Cmp::Ne }, rest, zero), &[Kind::Bool])[0]
            }
            1 | 2 => {
                let op = [Cmp::Eq, Cmp::Ne, Cmp::Lt, Cmp::Le, Cmp::Gt, Cmp::Ge, Cmp::Ult][self.r.below(7)];
                let (a, b) = (self.get(Kind::Int), self.get(Kind::Int));
                self.write(Op::Cmp(op, a, b), &[Kind::Bool])[0]
            }
            3 => {
                let op = [FloatCmp::Eq, FloatCmp::Ne, FloatCmp::Lt, FloatCmp::Le, FloatCmp::Gt, FloatCmp::Ge][self.r.below(6)];
                let (a, b) = (self.get(Kind::Float), self.get(Kind::Float));
                self.write(Op::FloatCmp(op, a, b), &[Kind::Bool])[0]
            }
            _ => {
                let c = self.condition();
                self.write(Op::One(One::Not, c), &[Kind::Bool])[0]
            }
        }
    }

    fn bools(&mut self) {
        let c = self.condition();
        match self.r.below(5) {
            0..=2 => {
                let kind = self.r.scalar();
                let (a, b) = (self.get(kind), self.get(kind));
                self.one(Op::Select(c, a, b), kind);
            }
            3 => {
                let kind = [Kind::Ptr, Kind::Bool][self.r.below(2)];
                let (a, b) = (self.get(kind), self.get(kind));
                let op = if self.r.once_in(2) { Cmp::Eq } else { Cmp::Ne };
                self.one(Op::Cmp(op, a, b), Kind::Bool);
            }
            _ => self.seen.push(c),
        }
    }

    /// Reads and writes parts of a box, or of items of a list
    fn memory(&mut self) {
        let row = self.r.once_in(2);
        let from = if row { &self.rows } else { &self.boxes };
        if from.is_empty() || self.r.once_in(4) {
            return self.numbers();
        }
        let p = from[self.r.below(from.len())];
        let (base, more) = if row {
            let index = self.index();
            let before = [0, 8, -16][self.r.below(3)];
            let at = self.write(Op::Item { base: p, index, size: 40, more: before }, &[Kind::Addr])[0];
            (at, ITEMS as i32 - before)
        } else if self.r.once_in(3) {
            let by = self.int(HEAD as i64);
            (self.write(Op::Offset(p, by), &[Kind::Addr])[0], 0)
        } else {
            (p, HEAD as i32)
        };
        for _ in 0..1 + self.r.below(5) {
            let (mem, at) = PARTS[self.r.below(PARTS.len())];
            if self.r.once_in(2) {
                self.one(Op::Load(mem, base, more + at), mem.kind());
            } else {
                let mut v = self.get(mem.kind());
                if mem == Mem::Tag {
                    let mask = self.int(0xffff_ffff);
                    v = self.write(Op::Bin(IntOp::And, v, mask), &[Kind::Int])[0];
                }
                self.write(Op::Store(mem, base, more + at, v), &[]);
            }
        }
    }

    /// One that was used before, when it is still there, or a new one
    fn index(&mut self) -> Val {
        self.indexes.retain(|v| self.seen.contains(v));
        if !self.indexes.is_empty() && self.r.once_in(2) {
            return self.indexes[self.r.below(self.indexes.len())];
        }
        let (any, mask) = (self.get(Kind::Int), self.int(ITEMS_THERE - 1));
        let index = self.one(Op::Bin(IntOp::And, any, mask), Kind::Int);
        self.indexes.push(index);
        index
    }

    /// Items of a list of Int, whose address is a part of the instruction
    fn numbers(&mut self) {
        if self.lists.is_empty() {
            return;
        }
        let p = self.lists[self.r.below(self.lists.len())];
        let index = self.index();
        let at = if self.r.once_in(3) {
            let three = self.int(3);
            let by = self.write(Op::Bin(IntOp::Shl, index, three), &[Kind::Int])[0];
            self.write(Op::Offset(p, by), &[Kind::Addr])[0]
        } else {
            self.write(Op::Item { base: p, index, size: 8, more: 0 }, &[Kind::Addr])[0]
        };
        if self.r.once_in(2) {
            let v = self.get(Kind::Int);
            self.write(Op::Store(Mem::Int, at, ITEMS as i32, v), &[]);
        }
        self.one(Op::Load(Mem::Int, at, ITEMS as i32), Kind::Int);
    }

    /// Makes one
    fn blocks(&mut self) {
        let new = |w: &mut Self, name: &str, args: &[i64]| {
            let args = args.iter().map(|n| w.int(*n)).collect();
            let p = w.one(Op::Rt(abi::find(name).unwrap(), args), Kind::Ptr);
            w.owned.push(p);
            p
        };
        match self.r.below(3) {
            0 => {
                let p = new(self, "block_new", &[BOX]);
                self.boxes.push(p);
                // It is no leaf, and is only used as itself.
                self.seen.pop();
            }
            n => {
                let p = new(self, "list_new", &[if n == 1 { INTS } else { ROWS }, ITEMS_THERE]);
                let len = self.int(ITEMS_THERE);
                self.write(Op::Store(Mem::Int, p, LEN as i32, len), &[]);
                if n == 1 { &mut self.lists } else { &mut self.rows }.push(p);
            }
        }
    }

    fn references(&mut self) {
        let leaf = self.get(Kind::Ptr);
        if self.boxes.is_empty() || self.r.once_in(3) {
            self.write(Op::Retain(leaf), &[]);
            self.ints();
            self.write(Op::Release(leaf), &[]);
            return;
        }
        let p = self.boxes[self.r.below(self.boxes.len())];
        let at = HEAD as i32 + PART_PTR;
        let old = self.write(Op::Load(Mem::Ptr, p, at), &[Kind::Ptr])[0];
        if self.r.once_in(2) {
            self.write(Op::Retain(leaf), &[]);
            self.write(Op::Store(Mem::Ptr, p, at, leaf), &[]);
            self.write(Op::Release(old), &[]);
        } else {
            self.write(Op::Retain(old), &[]);
            self.owned.push(old);
            self.seen.push(old);
        }
    }

    /// Uses many at once, so that all of them are alive before
    fn many(&mut self) {
        let kind = if self.r.once_in(2) { Kind::Int } else { Kind::Float };
        let values: Vec<Val> = (0..4 + self.r.below(24)).map(|_| self.get(kind)).collect();
        let mut sum = values[0];
        for v in &values[1..] {
            let op = if kind == Kind::Int { Op::Bin(IntOp::Add, sum, *v) } else { Op::Float2(FloatOp::Add, sum, *v) };
            sum = self.write(op, &[kind])[0];
        }
        self.seen.push(sum);
    }

    /// `c` leads to a rare block that fails, or that does something and comes back.
    fn maybe_fail(&mut self, c: Val) {
        let rare = self.next();
        let from = self.end(End::Trap);
        let (seen, owned) = (self.seen.len(), self.owned.len());
        self.block(Vec::new());
        self.func.blocks[rare as usize].cold = !self.r.once_in(4);
        let back = if self.r.once_in(2) {
            let args = vec![self.get(Kind::Int), self.get(Kind::Int), self.get(Kind::Int), self.int(0)];
            let status = self.write(Op::Rt(abi::find("fail_int").unwrap(), args), &[Kind::Int])[0];
            self.fail(status);
            None
        } else {
            let bits = vec![self.get(Kind::Int), self.get(Kind::Int)];
            self.one(Op::Rt(abi::find("float_rem").unwrap(), bits), Kind::Int);
            self.show(6);
            Some(self.now)
        };
        self.seen.truncate(seen);
        self.owned.truncate(owned);
        let on = self.next();
        self.block(Vec::new());
        self.func.blocks[from].end = End::Branch(c, to(rare), to(on));
        if let Some(back) = back {
            self.func.blocks[back].end = End::Jump(to(on));
        }
    }

    fn limits(&mut self) {
        let c = if self.r.once_in(2) {
            Op::Step(1 + self.r.below(300) as u32)
        } else {
            let (n, mask) = (self.get(Kind::Int), self.int(255));
            Op::StepBy(self.write(Op::Bin(IntOp::And, n, mask), &[Kind::Int])[0])
        };
        let c = self.write(c, &[Kind::Bool])[0];
        if self.r.once_in(4) {
            return self.seen.push(c);
        }
        let (now, rare) = (self.now, self.next());
        self.block(Vec::new());
        let args = vec![self.int(1), self.int(0)];
        let status = self.write(Op::Rt(abi::find("look").unwrap(), args), &[Kind::Int])[0];
        self.fail(status);
        self.func.blocks[now].end = End::Branch(c, to(rare), to(self.next()));
        self.block(Vec::new());
    }

    fn some_kinds(&mut self, most: usize) -> Vec<Kind> {
        (0..self.r.below(most)).map(|_| self.r.any()).collect()
    }

    /// Writes one way: the block, and the jump from its end with values for `kinds`. Gives the place of that end.
    fn arm(&mut self, params: Vec<Val>, kinds: &[Kind], size: usize, depth: u32) -> (usize, Vec<Val>) {
        let before = (self.seen.len(), self.owned.len(), self.boxes.len(), self.lists.len(), self.rows.len());
        self.block(params);
        self.body(size, depth + 1);
        let args = self.give_all(kinds);
        self.release_from(before.1);
        self.seen.truncate(before.0);
        self.owned.truncate(before.1);
        self.boxes.truncate(before.2);
        self.lists.truncate(before.3);
        self.rows.truncate(before.4);
        (self.now, args)
    }
    /// Where ways come together
    fn merge(&mut self, kinds: &[Kind], ways: Vec<(usize, Vec<Val>)>) {
        let on = self.next();
        for (from, args) in ways {
            self.func.blocks[from].end = End::Jump(To { block: on, args });
        }
        let params = self.params(kinds);
        self.owned.extend(params.iter().filter(|p| self.func.kinds[**p as usize] == Kind::Ptr));
        self.block(params);
    }

    fn either(&mut self, size: usize, depth: u32) {
        let c = self.condition();
        let from = self.now;
        let first = self.next();
        if self.r.once_in(3) {
            // One way has nothing of its own, so the values go along the jump itself.
            let kinds: Vec<Kind> = (0..self.r.below(5)).map(|_| self.r.scalar()).collect();
            let (end, args) = self.arm(Vec::new(), &kinds, size, depth);
            let direct: Vec<Val> = kinds.iter().map(|k| self.at_end_of(from, *k)).collect();
            let on = self.next();
            let (a, b) = (to(first), To { block: on, args: direct });
            self.func.blocks[from].end = if self.r.once_in(2) { End::Branch(c, a, b) } else { End::Branch(c, b, a) };
            return self.merge(&kinds, vec![(end, args)]);
        }
        let kinds = self.some_kinds(5);
        let mut ways = vec![self.arm(Vec::new(), &kinds, size, depth)];
        let second = self.next();
        ways.push(self.arm(Vec::new(), &kinds, size, depth));
        self.func.blocks[from].end = End::Branch(c, to(first), to(second));
        self.merge(&kinds, ways);
    }
    /// `if c { n += 1 }`, which may become code without a jump, and what looks nearly like it
    fn count(&mut self) {
        let c = self.condition();
        let kinds: Vec<Kind> = [Kind::Int].into_iter().chain((0..self.r.below(3)).map(|_| self.r.scalar())).collect();
        let values: Vec<Val> = kinds.iter().map(|k| self.get(*k)).collect();
        let n = if self.r.once_in(6) { self.get(Kind::Int) } else { values[0] };
        let by = self.r.int();
        // The number is made before the jump, or in the block with the addition.
        let mut k = (!self.r.once_in(3)).then(|| if self.r.once_in(4) { self.get(Kind::Int) } else { self.int(by) });
        let from = self.now;
        let more = self.next();
        self.block(Vec::new());
        self.func.blocks[more as usize].cold = false;
        let op = [OverOp::Add, OverOp::Sub, OverOp::Mul][self.r.below(3)];
        let k = *k.get_or_insert_with(|| self.int(by));
        let out = self.write(Op::Over(op, n, k), &[Kind::Int, Kind::Bool]);
        let seen = self.seen.len();
        self.maybe_fail(out[1]);
        self.seen.truncate(seen);
        let empty = self.next();
        self.block(Vec::new());
        let on = self.next();
        let none = if self.r.once_in(2) { empty } else { on };
        let args = |first| [first].into_iter().chain(values[1..].iter().copied()).collect::<Vec<Val>>();
        let a = to(more);
        let b = if none == on { To { block: on, args: args(values[0]) } } else { to(empty) };
        self.func.blocks[from].end = if self.r.once_in(2) { End::Branch(c, a, b) } else { End::Branch(c, b, a) };
        let after = empty as usize - 1;
        self.merge(&kinds, vec![(empty as usize, args(values[0])), (after, args(out[0]))]);
    }
    /// One that can be used at the end of an earlier block: a value from before everything that came after, or a constant
    fn at_end_of(&mut self, block: usize, kind: Kind) -> Val {
        if !self.r.once_in(3) {
            for _ in 0..8 {
                if !self.seen.is_empty() {
                    let v = self.seen[self.r.below(self.seen.len())];
                    if self.kind(v) == kind {
                        return v;
                    }
                }
            }
        }
        let v = self.value(kind);
        let op = match kind {
            Kind::Bool => Op::Bool(self.r.once_in(2)),
            Kind::Float => Op::Float(self.r.float().to_bits()),
            _ => Op::Int(self.r.int()),
        };
        self.func.blocks[block].insts.push(Inst { op, out: vec![v] });
        v
    }

    fn turns(&mut self, size: usize, depth: u32) {
        if self.loops >= 3 {
            return;
        }
        self.loops += 1;
        let kinds = self.some_kinds(6);
        let mut args = vec![self.int(0)];
        args.extend(self.give_all(&kinds));
        let head = self.next();
        self.end(End::Jump(To { block: head, args }));
        let count = self.value(Kind::Int);
        let mut params = vec![count];
        params.extend(self.params(&kinds));
        let owned: Vec<Val> = params.iter().copied().filter(|p| self.kind(*p) == Kind::Ptr).collect();
        self.block(params);
        let most = self.int(1 + self.r.0 as i64 % 5);
        let c = self.write(Op::Cmp(Cmp::Lt, count, most), &[Kind::Bool])[0];
        let start = self.now;
        // In the body the references of this turn go, and the next turn gets its own. After the loop they are ours.
        let before = self.owned.len();
        self.owned.extend(&owned);
        let body = self.next();
        let (from, mut args) = {
            let marks = (self.seen.len(), self.boxes.len(), self.lists.len(), self.rows.len());
            self.block(Vec::new());
            self.body(size, depth + 1);
            let args = self.give_all(&kinds);
            self.release_from(before);
            self.seen.truncate(marks.0);
            self.boxes.truncate(marks.1);
            self.lists.truncate(marks.2);
            self.rows.truncate(marks.3);
            self.owned.truncate(before);
            (self.now, args)
        };
        let one = self.int(1);
        args.insert(0, self.write(Op::Bin(IntOp::Add, count, one), &[Kind::Int])[0]);
        self.func.blocks[from].end = End::Jump(To { block: head, args });
        let on = self.next();
        self.func.blocks[start].end = End::Branch(c, to(body), to(on));
        self.owned.extend(&owned);
        self.block(Vec::new());
        self.loops -= 1;
    }

    fn choose(&mut self, size: usize, depth: u32) {
        let v = self.get(Kind::Int);
        let count = self.r.below(9);
        let v = if self.r.once_in(2) {
            let mask = self.int(7);
            self.write(Op::Bin(IntOp::And, v, mask), &[Kind::Int])[0]
        } else {
            v
        };
        let first = if self.r.once_in(3) { self.r.int() } else { 0 };
        let step = if self.r.once_in(4) { 1000 } else { 1 };
        let kinds = self.some_kinds(4);
        let from = self.now;
        let mut ways = Vec::new();
        let mut cases = Vec::new();
        for i in 0..count {
            let n = first.wrapping_add(i as i64 * step);
            if self.r.once_in(5) && !cases.is_empty() {
                // Two numbers with one way
                let same: &(i64, To) = &cases[0];
                cases.push((n, same.1.clone()));
            } else {
                cases.push((n, to(self.next())));
                ways.push(self.arm(Vec::new(), &kinds, size, depth));
            }
        }
        let other = to(self.next());
        ways.push(self.arm(Vec::new(), &kinds, size, depth));
        self.func.blocks[from].end = End::Switch(v, cases, other);
        self.merge(&kinds, ways);
    }

    fn runtime(&mut self) {
        match self.r.below(3) {
            0 => self.show(30),
            1 => {
                let bits = vec![self.get(Kind::Int), self.get(Kind::Int)];
                self.one(Op::Rt(abi::find("float_rem").unwrap(), bits), Kind::Int);
            }
            _ => {
                let texts = vec![self.write(Op::Static(0), &[Kind::Ptr])[0], self.write(Op::Static(1), &[Kind::Ptr])[0]];
                self.one(Op::Rt(abi::find("text_equal").unwrap(), texts), Kind::Bool);
            }
        }
    }

    fn call(&mut self) {
        // In loops inside of loops the calls would take too long.
        if self.at + 1 >= self.signatures.len() || self.loops > 1 {
            return;
        }
        let f = self.at + 1 + self.r.below(self.signatures.len() - self.at - 1);
        let (params, results, is_value) = &self.signatures[f];
        let counts = self.r.once_in(2);
        let deep = counts.then(|| self.write(Op::Enter, &[Kind::Bool])[0]);
        if let Some(deep) = deep {
            let (now, rare) = (self.now, self.next());
            self.block(Vec::new());
            self.write(Op::Leave, &[]);
            let site = vec![self.int(0)];
            let status = self.write(Op::Rt(abi::find("too_deep").unwrap(), site), &[Kind::Int])[0];
            self.fail(status);
            let on = self.next();
            self.func.blocks[now].end = End::Branch(deep, to(rare), to(on));
            self.block(Vec::new());
        }
        let out = if *is_value {
            // Its first argument stays ours.
            let mut args = vec![self.get(Kind::Ptr)];
            args.extend(self.give_all(&params[1..]));
            let code = self.write(Op::Func(f as u32), &[Kind::Addr])[0];
            self.write(Op::CallPtr(code, args, results.clone()), results)
        } else {
            let args = self.give_all(params);
            self.write(Op::Call(f as u32, args), results)
        };
        if counts {
            self.write(Op::Leave, &[]);
        }
        let zero = self.int(0);
        let bad = self.write(Op::Cmp(Cmp::Ne, out[0], zero), &[Kind::Bool])[0];
        let (now, rare) = (self.now, self.next());
        self.block(Vec::new());
        self.fail(out[0]);
        let on = self.next();
        self.func.blocks[now].end = End::Branch(bad, to(rare), to(on));
        self.block(Vec::new());
        for v in &out[1..] {
            self.seen.push(*v);
            if self.kind(*v) == Kind::Ptr {
                self.owned.push(*v);
            }
        }
    }
}

fn to(block: Block) -> To {
    To { block, args: Vec::new() }
}

/// Words for the parameters. A ptr is null.
pub fn arguments(r: &mut Random, kinds: &[Kind]) -> Vec<u64> {
    kinds
        .iter()
        .map(|k| match k {
            Kind::Int => r.int() as u64,
            Kind::Bool => r.below(2) as u64,
            Kind::Float => r.float().to_bits(),
            Kind::Ptr | Kind::Addr => 0,
        })
        .collect()
}
