//! What runs: one flat list of instructions for a machine with registers. The slots of a function are its first registers.
use crate::shared::SharedOp;
use std::cmp::Ordering;
use std::sync::Arc;
use tanda_core::ast::BinOp;
use tanda_core::builtins::{Builtin, Cost};
use tanda_core::types::EnumType;
use tanda_core::value::Key;
use tanda_core::{Span, Type, Value};

/// A register, counted from the first one of the running function.
pub type R = u16;

/// `d` is where the result goes. An instruction that says "takes" leaves the register empty, so that the value has one owner less
/// and can be changed without a copy. `to` is the position of the next instruction when it jumps.
#[derive(Debug, Clone, Copy)]
pub enum Op {
    Copy(R, R),
    /// Takes the second one
    Move(R, R),
    Clear(R),
    Const(R, u32),
    Int(R, i32),
    Bool(R, bool),
    Unit(R),
    /// A copy of a text that may be held as a buffer that grows
    Text(R, R),

    AddInt(R, R, R),
    SubInt(R, R, R),
    MulInt(R, R, R),
    DivInt(R, R, R),
    RemInt(R, R, R),
    /// Also subtracts
    AddIntK(R, R, i32),
    MulIntK(R, R, i32),
    DivIntK(R, R, i32),
    RemIntK(R, R, i32),
    NegInt(R, R),
    AddFloat(R, R, R),
    SubFloat(R, R, R),
    MulFloat(R, R, R),
    DivFloat(R, R, R),
    RemFloat(R, R, R),
    NegFloat(R, R),
    ToFloat(R, R),
    Sqrt(R, R),
    /// With a number of `Code::floats`. Also subtracts.
    AddFloatK(R, R, u32),
    MulFloatK(R, R, u32),
    DivFloatK(R, R, u32),

    Jump {
        to: u32,
    },
    /// Jumps back
    Loop {
        to: u32,
    },
    JumpTrue {
        a: R,
        to: u32,
    },
    JumpFalse {
        a: R,
        to: u32,
    },
    JumpLt {
        a: R,
        b: R,
        to: u32,
    },
    JumpLe {
        a: R,
        b: R,
        to: u32,
    },
    JumpEq {
        a: R,
        b: R,
        to: u32,
    },
    JumpNe {
        a: R,
        b: R,
        to: u32,
    },
    JumpLtK {
        a: R,
        k: i32,
        to: u32,
    },
    JumpLeK {
        a: R,
        k: i32,
        to: u32,
    },
    JumpGtK {
        a: R,
        k: i32,
        to: u32,
    },
    JumpGeK {
        a: R,
        k: i32,
        to: u32,
    },
    /// These two also take values that are not Int, which are never equal
    JumpEqK {
        a: R,
        k: i32,
        to: u32,
    },
    JumpNeK {
        a: R,
        k: i32,
        to: u32,
    },
    JumpFloat {
        test: Test,
        a: R,
        b: R,
        to: u32,
    },
    /// With a number of `Code::floats`
    JumpFloatK {
        test: Test,
        a: R,
        k: u32,
        to: u32,
    },
    /// Any two values. Bit 0 of `free` clears `a` and bit 1 clears `b`.
    JumpCmp {
        test: Test,
        free: u8,
        a: R,
        b: R,
        to: u32,
    },
    JumpEqConst {
        free: bool,
        a: R,
        k: u32,
        to: u32,
    },
    JumpNeConst {
        free: bool,
        a: R,
        k: u32,
        to: u32,
    },
    /// The constant is a range, and here both of its ends belong to it
    JumpOutside {
        a: R,
        k: u32,
        to: u32,
    },
    /// When the value is not this variant
    JumpNot {
        a: R,
        variant: u16,
        to: u32,
    },

    /// Puts both ends in this register and the next one
    SplitRange(R),
    /// Stops when it is Json that is not a list
    CheckList(R),
    /// While `s` < `s + 1`: gives `s` to `d`, adds 1 and jumps
    NextInt {
        s: R,
        d: R,
        to: u32,
    },
    /// While there are more: gives the item of the list `s` at position `s + 1` to `d`, adds 1 to the position and jumps
    NextItem {
        s: R,
        d: R,
        to: u32,
    },
    NextPair {
        s: R,
        k: R,
        v: R,
        to: u32,
    },
    /// The position is in bytes
    NextChar {
        s: R,
        d: R,
        to: u32,
    },

    /// Its arguments are from `start` on, which is where its registers begin
    Call {
        d: R,
        start: R,
        func: u32,
    },
    CallValue {
        d: R,
        f: R,
        start: R,
    },
    /// Takes it
    Ret(R),
    /// `kind` is a position in `Code::lambdas`. Takes the captured values from `start` on.
    Closure {
        d: R,
        start: R,
        kind: u32,
    },
    Pure {
        d: R,
        start: R,
        call: u32,
    },
    Host {
        d: R,
        start: R,
        call: u32,
    },
    /// What a view does with a value: the builtin of `call` writes its result at the end of the text in `d`.
    Html {
        d: R,
        start: R,
        call: u32,
    },
    Change {
        d: R,
        slot: R,
        start: R,
        call: u32,
    },
    /// Calls a function of a library. Its arguments stand from `start` on, and the ones that it writes into are taken from their places.
    Foreign {
        d: R,
        start: R,
        call: u32,
    },
    ParMap {
        d: R,
        list: R,
        f: R,
    },
    WebServe {
        d: R,
        addr: R,
    },
    /// Puts a place into `d` and jumps, when a page is being served that `f` can come into later. `a` is what stands there until then.
    Later {
        d: R,
        f: R,
        a: R,
        to: u32,
    },
    /// Puts the part with this key into `d` and jumps, when there is one that is not too old
    CacheGet {
        d: R,
        key: R,
        to: u32,
    },
    CachePut {
        key: R,
        seconds: R,
        a: R,
    },
    CacheForget {
        d: R,
        key: R,
    },
    WebAllowOrigin {
        d: R,
        origin: R,
    },
    WsRecv {
        d: R,
        ws: R,
    },
    WsSend {
        d: R,
        ws: R,
        msg: R,
    },
    WsJoin {
        d: R,
        ws: R,
        room: R,
    },
    WsLeave {
        d: R,
        ws: R,
        room: R,
    },
    WsBroadcast {
        d: R,
        ws: R,
        room: R,
        msg: R,
    },
    WsClose {
        d: R,
        ws: R,
    },
    /// Method, address, body and headers are in four registers from `start` on. It takes them.
    WebAsk {
        d: R,
        start: R,
    },
    /// `web_use(value)`: `at` is the position of the service that it stands for.
    WebUse {
        d: R,
        a: R,
        at: u32,
    },
    /// `web_tick(seconds)`
    WebTick {
        d: R,
        a: R,
    },
    /// `openapi(title, version)`, with all the rest in the constant `k`
    OpenApi {
        d: R,
        title: R,
        version: R,
        k: u32,
    },
    Mistakes {
        d: R,
        a: R,
    },
    /// What `shared` and its methods do. The arguments are in registers from `start` on. It takes them.
    Shared {
        d: R,
        start: R,
        what: SharedOp,
    },
    /// The body of a `next(req)` that a middleware got, with its number
    WebNext {
        d: R,
        req: R,
        id: R,
    },
    /// The body of a `next()` that an interceptor got
    WebInner {
        d: R,
        id: R,
    },
    /// Begins a transaction of the database in `a`, which an error on the way rolls back
    Begin {
        d: R,
        a: R,
    },
    /// Ends the transaction that began last, with what its function gave
    End {
        a: R,
    },
    ServiceRun {
        d: R,
        name: R,
        tick: R,
    },
    /// Counts the weight of this value
    Cost(R),
    Print(R),
    Fail(R),

    NewList(R),
    /// Takes `n` values from `start` on, like the next three
    List {
        d: R,
        start: R,
        n: u16,
    },
    Tuple {
        d: R,
        start: R,
        n: u16,
    },
    Record {
        d: R,
        start: R,
        shape: u32,
    },
    Enum {
        d: R,
        start: R,
        of: u32,
    },
    NewMap(R),
    /// Takes the value
    Push(R, R),
    /// Takes the Option and adds what is inside
    PushSome(R, R),
    Extend(R, R),
    /// Takes the value
    Insert {
        map: R,
        k: R,
        v: R,
    },
    Len(R, R),
    MapGet {
        d: R,
        map: R,
        k: R,
    },
    /// The value of the key, or `other`
    MapGetOr {
        d: R,
        map: R,
        k: R,
        other: R,
    },
    /// Takes both lists. The second one has what the function gave for each item of the first one.
    Combine {
        how: How,
        d: R,
        list: R,
        keys: R,
    },
    /// Takes it
    Wrap {
        how: Wrap,
        d: R,
        a: R,
    },
    /// What is inside of an Option, Result or enum
    Payload {
        d: R,
        a: R,
        i: u16,
    },
    /// Of a record or tuple
    Field {
        d: R,
        a: R,
        i: u16,
    },
    /// `d = a[i].field`, where `a` is a list of records. The record is not shared for it.
    ItemField {
        d: R,
        a: R,
        i: R,
        field: u16,
    },
    /// Takes the value
    SetField {
        a: R,
        i: u16,
        v: R,
    },
    JsonField {
        d: R,
        a: R,
        key: u32,
    },
    Index {
        d: R,
        a: R,
        i: R,
    },
    Slice {
        d: R,
        a: R,
        i: R,
    },
    /// Changes what a path leads to. Takes the value.
    Set {
        slot: R,
        v: R,
        path: u32,
    },
    /// The value that a path leads to. `takes` in the path says that it is moved out, and nothing is left there.
    Take {
        d: R,
        slot: R,
        path: u32,
    },
    /// `slot[at].field = v` or `op=`, where `slot` is a list of records and `v` a number. Takes the value.
    SetItemField {
        op: Option<BinOp>,
        slot: R,
        at: R,
        field: u16,
        v: R,
    },
    Range {
        d: R,
        a: R,
        b: R,
        inclusive: bool,
    },
    RangeToList(R, R),
    /// Takes it. `convert` is false when the type says that it already has the form of Json, with other Json data inside.
    ToJson {
        d: R,
        a: R,
        convert: bool,
    },
    Join {
        d: R,
        parts: u32,
    },
    /// Adds at the end of a text that belongs to one variable
    Append(R, R),
    AppendConst(R, u32),

    /// Until `EndTry`, an error goes to `d` and jumps
    Try {
        d: R,
        to: u32,
    },
    EndTry,
    /// `x?` of an empty Option or Result that ends the program
    Empty(R),
    Failed(u32),
    /// No arm of a match fits, which the checker rules out
    NoArm,
    /// Debugger stop point (index into `Code::stops`). Never emitted when `debug == false`.
    Stop(u32),
}

impl Op {
    pub fn target(&mut self) -> Option<&mut u32> {
        use Op::*;
        match self {
            Jump { to }
            | Loop { to }
            | JumpTrue { to, .. }
            | JumpFalse { to, .. }
            | JumpLt { to, .. }
            | JumpLe { to, .. }
            | JumpEq { to, .. }
            | JumpNe { to, .. }
            | JumpLtK { to, .. }
            | JumpLeK { to, .. }
            | JumpGtK { to, .. }
            | JumpGeK { to, .. }
            | JumpEqK { to, .. }
            | JumpNeK { to, .. }
            | JumpFloat { to, .. }
            | JumpFloatK { to, .. }
            | JumpCmp { to, .. }
            | JumpEqConst { to, .. }
            | JumpNeConst { to, .. }
            | JumpOutside { to, .. }
            | JumpNot { to, .. }
            | Later { to, .. }
            | CacheGet { to, .. }
            | NextInt { to, .. }
            | NextItem { to, .. }
            | NextPair { to, .. }
            | NextChar { to, .. }
            | Try { to, .. } => Some(to),
            _ => None,
        }
    }
}

/// `NotLt` is not `Ge`: with NaN both `<` and `>=` are false.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Test {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    NotLt,
    NotLe,
    NotGt,
    NotGe,
}

impl Test {
    pub fn not(self) -> Test {
        use Test::*;
        match self {
            Lt => NotLt,
            Le => NotLe,
            Gt => NotGt,
            Ge => NotGe,
            Eq => Ne,
            Ne => Eq,
            NotLt => Lt,
            NotLe => Le,
            NotGt => Gt,
            NotGe => Ge,
        }
    }
    #[inline(always)]
    pub fn holds(self, order: Option<Ordering>) -> bool {
        use Ordering::*;
        match self {
            Test::Lt => order == Some(Less),
            Test::Le => matches!(order, Some(Less | Equal)),
            Test::Gt => order == Some(Greater),
            Test::Ge => matches!(order, Some(Greater | Equal)),
            Test::Eq => order == Some(Equal),
            Test::Ne => order != Some(Equal),
            Test::NotLt => order != Some(Less),
            Test::NotLe => !matches!(order, Some(Less | Equal)),
            Test::NotGt => order != Some(Greater),
            Test::NotGe => !matches!(order, Some(Greater | Equal)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    Sort,
    Min,
    Max,
    Group,
    Partition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrap {
    Some,
    Ok,
    Err,
}

/// One function or closure.
#[derive(Debug, Clone, Default)]
pub struct Proto {
    pub start: usize,
    pub regs: usize,
    pub params: usize,
    /// Some register may own memory, so all of them are cleared at the end
    pub owns: bool,
    pub does: Does,
    /// Name of this function (filled only when `debug == true`).
    pub name: String,
}

/// What a function does, to know if `par_map` may and should use threads.
#[derive(Debug, Clone, Default)]
pub struct Does {
    pub calls: Vec<u32>,
    /// Calls a function that is only known when it runs
    pub unknown: bool,
    pub tries: bool,
    pub writes: bool,
    /// Uses a builtin of the host, which may wait for something
    pub host: bool,
    /// Uses `par_map`
    pub maps: bool,
    /// Looks into a `Shared`, or changes one. What others do meanwhile would be different each time.
    pub shares: bool,
    /// Only a few simple steps: not worth a thread
    pub light: bool,
    /// Changes something that another request could see, or may: a server runs no other request beside it. See `beside.rs`.
    pub alone: bool,
}

#[derive(Debug, Clone)]
pub enum PartCode {
    Text(Arc<str>),
    /// Shown as text, with the format when there is one. True clears the register.
    Reg(R, Option<Arc<str>>, bool),
}

/// What it costs to make a text of parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Price {
    /// The weight of the text
    Whole,
    /// The weight of each part from this one on
    Parts { from: usize },
}

#[derive(Debug, Clone, Copy)]
pub enum StepCode {
    Field(u32),
    Index(R),
}

#[derive(Debug, Clone)]
pub struct SetCode {
    pub path: Vec<StepCode>,
    pub op: Option<BinOp>,
    /// It puts Json data into Json data, at most this many levels inside
    pub json: Option<usize>,
    /// The last step is a key in a register that nothing reads afterwards, so a new entry of a map can have it
    pub takes: bool,
}

pub struct CallCode {
    pub builtin: &'static Builtin,
    pub lib: Option<tanda_std::Lib>,
    /// For `Op::Html`
    pub write: Option<tanda_std::ViewFn>,
    pub cost: Cost,
    /// Too many values in its result are a mistake of its text and not a limit of the run.
    pub cuts: bool,
    pub types: Vec<Type>,
    pub args: usize,
    pub path: Vec<StepCode>,
    /// The levels of Json data that are around what `json.set` puts there
    pub above: usize,
}

pub struct ForeignCode {
    pub function: Arc<tanda_core::Extern>,
    /// What it writes into: which argument, and the register and the path of the place
    pub outs: Vec<(usize, R, Vec<StepCode>)>,
}

/// A condition that did not hold.
#[derive(Debug, Clone)]
pub struct FailCode {
    pub code: &'static str,
    pub text: String,
    pub sides: Option<(R, R)>,
    pub msg: Option<R>,
}

pub struct Shape {
    pub name: Option<Arc<str>>,
    pub names: Arc<[Arc<str>]>,
}

pub struct CompiledRoute {
    pub method: String,
    pub path: String,
    pub func: u32,
    pub params: Vec<tanda_core::hir::RouteParam>,
    pub gives: tanda_core::hir::RouteGives,
    pub wrap: tanda_core::hir::RouteWrap,
    pub status: Option<u16>,
    pub title: Option<String>,
    pub fails: tanda_core::hir::RouteFails,
    pub error: Option<Type>,
    /// Its functions are those of the code.
    pub around: tanda_core::hir::Around,
}

/// One place where the debugger can pause (`Op::Stop(index)`).
#[derive(Debug, Clone)]
pub struct StopInfo {
    pub span: Span,
    pub line: usize,
    pub col: usize,
    pub func: String,
    /// Visible local variables at this point: (register, name, type).
    pub vars: Vec<(R, String, Type)>,
}

#[derive(Default)]
pub struct Code {
    pub ops: Vec<Op>,
    /// The place in the source of each instruction
    pub spans: Vec<Span>,
    pub protos: Vec<Proto>,
    pub consts: Vec<Value>,
    pub floats: Vec<f64>,
    pub keys: Vec<Key>,
    pub calls: Vec<CallCode>,
    pub foreign: Vec<ForeignCode>,
    pub routes: Vec<CompiledRoute>,
    /// The functions with `@every`
    pub jobs: Vec<tanda_core::hir::Job>,
    /// What stands around the routes, the shortest path first. Their functions are those of the code.
    pub places: Vec<tanda_core::hir::Area>,
    /// What they can ask for, each one after those that it is made from. Their functions are those of the code too.
    pub services: Vec<tanda_core::hir::Service>,
    /// What structs ask of their fields. Their functions are those of the code too.
    pub rules: Vec<tanda_core::rules::Rules>,
    /// The functions behind `next(req)` and `next()`
    pub nexts: (u32, u32),
    pub shapes: Vec<Shape>,
    pub enums: Vec<(Arc<EnumType>, u32, usize)>,
    /// Function, and how many values it captures
    pub lambdas: Vec<(u32, usize)>,
    pub sets: Vec<SetCode>,
    pub parts: Vec<(Vec<PartCode>, Price)>,
    pub fails: Vec<FailCode>,
    /// Stop table for the debugger. Empty when `debug == false`.
    pub stops: Vec<StopInfo>,
    /// Compiled with `debug == true` (runs single-threaded, preserves locals).
    pub debug: bool,
    /// It can nest values or calls of the machine itself deeply, and needs a big stack
    pub deep: bool,
}

impl Code {
    /// Makes sure of what the fast part of the machine relies on without looking: no register is outside of its function, no jump goes
    /// outside of the code, and the last instruction does not go on to the next one.
    pub fn verify(&mut self) -> bool {
        use Op::*;
        self.ops.push(NoArm);
        self.spans.push(Span::default());
        let end = self.ops.len();
        let mut starts: Vec<(usize, usize)> = self.protos.iter().map(|p| (p.start, p.regs)).collect();
        starts.sort_unstable();
        let mut next = starts.into_iter().peekable();
        let mut regs = 0;
        #[allow(clippy::needless_range_loop)]
        for i in 0..end {
            while let Some((_, n)) = next.next_if(|(start, _)| *start == i) {
                regs = n;
            }
            let mut op = self.ops[i];
            if op.target().is_some_and(|to| *to as usize >= end) {
                return false;
            }
            let highest = match op {
                Copy(a, b) | Move(a, b) | Push(a, b) => a.max(b),
                Clear(a) | Const(a, _) | Int(a, _) | Bool(a, _) | Ret(a) => a,
                AddInt(a, b, c) | SubInt(a, b, c) | MulInt(a, b, c) | DivInt(a, b, c) | RemInt(a, b, c) => a.max(b).max(c),
                AddFloat(a, b, c) | SubFloat(a, b, c) | MulFloat(a, b, c) | DivFloat(a, b, c) => a.max(b).max(c),
                AddIntK(a, b, _) | MulIntK(a, b, _) | DivIntK(a, b, _) | RemIntK(a, b, _) => a.max(b),
                AddFloatK(a, b, _) | MulFloatK(a, b, _) | DivFloatK(a, b, _) => a.max(b),
                NegInt(a, b) | NegFloat(a, b) | ToFloat(a, b) | Sqrt(a, b) | Len(a, b) => a.max(b),
                JumpFloatK { a, .. } => a,
                JumpTrue { a, .. } | JumpFalse { a, .. } | JumpLtK { a, .. } | JumpLeK { a, .. } | JumpGtK { a, .. } => a,
                JumpGeK { a, .. } | JumpEqK { a, .. } | JumpNeK { a, .. } | JumpEqConst { a, .. } | JumpNeConst { a, .. } => a,
                JumpOutside { a, .. } | JumpNot { a, .. } => a,
                JumpLt { a, b, .. } | JumpLe { a, b, .. } | JumpEq { a, b, .. } | JumpNe { a, b, .. } => a.max(b),
                JumpFloat { a, b, .. } => a.max(b),
                NextInt { s, d, .. } | NextItem { s, d, .. } => d.max(s.saturating_add(1)),
                Call { d, .. } | Try { d, .. } => d,
                CallValue { d, f, .. } => d.max(f),
                ParMap { d, list, f } => d.max(list).max(f),
                WebServe { d, addr } => d.max(addr),
                Later { d, f, a, .. } => d.max(f).max(a),
                CacheGet { d, key, .. } | CacheForget { d, key } => d.max(key),
                CachePut { key, seconds, a } => key.max(seconds).max(a),
                WebAllowOrigin { d, origin } => d.max(origin),
                WsRecv { d, ws } | WsClose { d, ws } => d.max(ws),
                WsSend { d, ws, msg } => d.max(ws).max(msg),
                WsJoin { d, ws, room } | WsLeave { d, ws, room } => d.max(ws).max(room),
                WsBroadcast { d, ws, room, msg } => d.max(ws).max(room).max(msg),
                ServiceRun { d, name, tick } => d.max(name).max(tick),
                WebAsk { d, start } => d.max(start.saturating_add(3)),
                WebUse { d, a, .. } | WebTick { d, a } | Mistakes { d, a } => d.max(a),
                OpenApi { d, title, version, .. } => d.max(title).max(version),
                Shared { d, start, what } => d.max(start.saturating_add(what.args() as R - 1)),
                WebNext { d, req, id } => d.max(req).max(id),
                WebInner { d, id } => d.max(id),
                Begin { d, a } => d.max(a),
                End { a } => a,
                Field { d, a, .. } => d.max(a),
                Index { d, a, i } | ItemField { d, a, i, .. } => d.max(a).max(i),
                SetItemField { slot, at, v, .. } => slot.max(at).max(v),
                // The rest looks at each register when it runs.
                _ => continue,
            };
            if highest as usize >= regs {
                return false;
            }
        }
        true
    }

    /// For each function: may a server run it for one request while it runs others? Not when it, what it calls, or a function that it may
    /// be given could change something that another request sees. `beside.rs` says what that is.
    pub fn beside(&self) -> Vec<bool> {
        let consts = self.consts.iter().filter_map(|value| match value {
            Value::Func(any) => any.downcast_ref::<Closure>().map(|f| f.func),
            _ => None,
        });
        // All that a program can hold as a value. A call of a value may be any of them.
        let values: Vec<u32> = self.lambdas.iter().map(|(func, _)| *func).chain(consts).collect();
        let mut beside: Vec<bool> = self.protos.iter().map(|proto| !proto.does.alone).collect();
        loop {
            let any_value = values.iter().all(|func| beside[*func as usize]);
            let mut changed = false;
            for (at, proto) in self.protos.iter().enumerate() {
                let does = &proto.does;
                if beside[at] && !(does.calls.iter().all(|func| beside[*func as usize]) && (any_value || !does.unknown)) {
                    (beside[at], changed) = (false, true);
                }
            }
            if !changed {
                return beside;
            }
        }
    }

    /// Whether several threads may run this function at once. A `try` that takes back changes to files would also take back those of
    /// the others, so a function that may do both runs alone, and so does one that uses a `Shared`.
    /// The second part says whether it may wait for something outside, so that more threads than processors make sense.
    pub fn parallel(&self, func: u32) -> (bool, bool) {
        let (mut seen, mut todo) = (vec![false; self.protos.len()], vec![func]);
        let (mut tries, mut writes, mut host, mut shares) = (false, false, false, false);
        while let Some(func) = todo.pop() {
            if std::mem::replace(&mut seen[func as usize], true) {
                continue;
            }
            let does = &self.protos[func as usize].does;
            tries |= does.tries;
            writes |= does.writes;
            host |= does.host;
            shares |= does.shares;
            todo.extend(&does.calls);
            if does.unknown {
                todo.extend(0..self.protos.len() as u32);
            }
        }
        (!(tries && writes) && !shares, host)
    }
}

/// What a `Value::Func` holds.
pub struct Closure {
    pub func: u32,
    pub captures: Vec<Value>,
}

/// A closure can hold a closure that holds a closure, and so on. They are freed one after the other and not one inside the other.
impl Drop for Closure {
    fn drop(&mut self) {
        use std::cell::RefCell;
        thread_local!(static WAITING: RefCell<Option<Vec<Vec<Value>>>> = const { RefCell::new(None) });
        if self.captures.is_empty() {
            return;
        }
        let captures = std::mem::take(&mut self.captures);
        let first = WAITING.try_with(|w| {
            let mut w = w.borrow_mut();
            match &mut *w {
                Some(waiting) => {
                    waiting.push(captures);
                    false
                }
                None => {
                    *w = Some(vec![captures]);
                    true
                }
            }
        });
        if first == Ok(true) {
            while let Some(next) = WAITING.with(|w| w.borrow_mut().as_mut().and_then(Vec::pop)) {
                drop(next);
            }
            WAITING.with(|w| *w.borrow_mut() = None);
        }
    }
}
