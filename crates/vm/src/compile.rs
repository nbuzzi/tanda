//! From the tree of the checker to instructions, in one pass over each function that is reached.
//!
//! Two rules keep it correct. The register of a result is written last, when everything that it is made of has been read, so that
//! `x = [x[1], x[0]]` can write straight into `x`. And a variable is read in place, without a copy, unless something that runs before
//! the reading instruction disturbs it.
use crate::code::*;
use crate::info::{heap, indexes, parts, records, Info};
use crate::shared::SharedOp;
use std::collections::HashMap;
use std::mem::replace;
use std::ptr::null;
use std::sync::Arc;
use tanda_core::ast::{BinOp, UnOp};
use tanda_core::builtins::{self, Run};
use tanda_core::hir::{self, Expr, ExprKind, Func, Lambda, Part, Pat, Place, Step};
use tanda_core::rules::Rules;
use tanda_core::types::Shape as Fields;
use tanda_core::value::{EnumValue, Key};
use tanda_core::{Effect, Error, Span, Type, Value};
use tanda_std::Lib;

/// More than this in one function is refused. Registers are numbered with 16 bits, and one instruction may need a few more.
const MAX_REGS: usize = 65_000;

pub fn compile<'e>(hir: &'e hir::Program, main: &'e Func) -> Result<Code, Error> {
    let mut c = Compiler::new(hir);
    let proto = c.proto(main.params, true);
    c.queue.push((proto, Job::Func(main)));
    c.finish()
}

/// Compiles with `Op::Stop` instructions before statements, block values, and lambdas,
/// keeping all local variables alive and intact for inspection.
pub fn compile_debug<'e>(hir: &'e hir::Program, main: &'e Func, source: &'e str) -> Result<Code, Error> {
    let mut c = Compiler::new(hir);
    c.debug = true;
    c.source = Some(source);
    c.out.debug = true;
    let proto = c.proto(main.params, true);
    c.queue.push((proto, Job::Func(main)));
    c.finish()
}

/// The program and all of its functions, each one after the program at its own position. Refuses types with more than `levels` inside of
/// each other.
pub fn compile_all(hir: &hir::Program, levels: usize) -> Result<Code, Error> {
    let mut c = Compiler::new(hir);
    c.levels = Some((levels, HashMap::new()));
    let proto = c.proto(0, true);
    c.queue.push((proto, Job::Func(&hir.main)));
    for (i, f) in (0..).zip(&hir.funcs) {
        let proto = c.func(i);
        // It may be called with arguments that nobody else holds on to.
        c.out.protos[proto as usize].owns = f.types.iter().any(heap);
        c.span = f.span;
        f.types.iter().chain([&f.result]).for_each(|ty| c.shallow(ty));
    }
    if let Some(error) = c.error.take() {
        return Err(error);
    }
    c.finish()
}

/// Where the value of an expression goes.
#[derive(Clone, Copy, PartialEq)]
enum Dst {
    None,
    Reg(R),
    /// Out of the function
    Ret,
}

/// A register to read from. When it is not a temporary one it belongs to a variable.
#[derive(Clone, Copy)]
struct Operand {
    reg: R,
    temp: bool,
}

enum Job<'e> {
    Func(&'e Func),
    Lambda(&'e Lambda, Span, Vec<(String, Type)>),
}

/// A function given to a builtin such as `map`. A lambda that is written there becomes part of the loop.
enum Callee<'e> {
    Inline(&'e Lambda),
    Direct(u32),
    Value(Operand),
}

enum Exit {
    Ret,
    /// The result goes to a register, and the jumps to the end
    Jump {
        result: R,
        jumps: Vec<usize>,
        bound: usize,
        live: usize,
    },
}

enum Next {
    Back(u32),
    Jumps(Vec<usize>),
}

struct Around {
    /// The whole loop: where its turns are counted
    span: Span,
    breaks: Vec<usize>,
    next: Next,
    trys: u32,
    bound: usize,
    live: usize,
}

/// The function that is being compiled, or the lambda inside of it that becomes part of it.
struct Scope<'e> {
    /// The register of each slot
    map: Vec<R>,
    /// For a slot that is held field by field: the fields that are read, and the register of each
    split: Vec<Vec<(u32, R)>>,
    /// A parameter that stands for an item of a list of records, of which only fields are read: the slot, the register of the list
    /// and the one of the position. Each read takes the field out of the list.
    place: Option<(u32, R, R)>,
    info: Info<'e>,
    exit: Exit,
    trys: u32,
    loops: Vec<Around>,
}

/// What a loop goes over. `state` and the register after it hold the values and the position.
struct Iter {
    state: R,
    kind: Kind,
    enter: usize,
    /// For `Places`: the position and its end
    count: R,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Ints,
    Items,
    /// The positions of the items of a list, for a body that reads the items where they are
    Places,
    Pairs,
    Chars,
}

struct Compiler<'e> {
    hir: &'e hir::Program,
    out: Code,
    funcs: Vec<Option<u32>>,
    /// The most levels that a type may have, when there is a limit, and those of the records and enums that were seen
    levels: Option<(usize, HashMap<*const (), usize>)>,
    queue: Vec<(u32, Job<'e>)>,
    shapes: Vec<*const Fields>,
    scope: Scope<'e>,
    /// The loop that is being written gives the function the position of each item in this register, of the list in that one
    places: Option<(R, R)>,
    next: usize,
    regs: usize,
    /// Registers that hold a text as a buffer
    grows: Vec<bool>,
    /// Registers of variables that own memory and are still in scope. They are cleared at the end of their block.
    bound: Vec<R>,
    /// Other registers that own memory while the parts after them run: arguments that are ready, what a loop goes over and its item.
    /// A jump from there lets go of them, or the next change of the same value would have to copy it.
    live: Vec<R>,
    /// Every register that got into `bound` or `live` inside of a `try`. An error may leave a value in any of them.
    left: Vec<R>,
    span: Span,
    does: Does,
    /// A register of this function may own memory
    owns: bool,
    debug: bool,
    source: Option<&'e str>,
    fn_name: String,
    /// Slot metadata (name, type) for the current function/lambda, populated only when `debug == true`.
    slot_meta: HashMap<u32, (String, Type)>,
    /// Currently declared & live variables for the debugger: (reg, name, type).
    vars: Vec<(R, String, Type)>,
    error: Option<Error>,
}

impl<'e> Compiler<'e> {
    fn new(hir: &'e hir::Program) -> Self {
        let scope = Scope { map: vec![], split: vec![], place: None, info: Info::default(), exit: Exit::Ret, trys: 0, loops: vec![] };
        Compiler {
            hir,
            out: Code::default(),
            funcs: vec![None; hir.funcs.len()],
            levels: None,
            queue: vec![],
            shapes: vec![],
            scope,
            places: None,
            next: 0,
            regs: 0,
            grows: vec![],
            bound: vec![],
            live: vec![],
            left: vec![],
            span: Span::default(),
            does: Does::default(),
            owns: false,
            debug: false,
            source: None,
            fn_name: String::new(),
            slot_meta: HashMap::new(),
            vars: vec![],
            error: None,
        }
    }

    fn finish(mut self) -> Result<Code, Error> {
        for route in &self.hir.routes {
            let func = self.func(route.func);
            self.out.protos[func as usize].owns = true;
            let around = self.around(&route.around);
            self.out.routes.push(CompiledRoute {
                method: route.method.clone(),
                path: route.path.clone(),
                func,
                params: route.params.clone(),
                gives: route.gives,
                wrap: route.wrap,
                status: route.status,
                title: route.title.clone(),
                fails: route.fails,
                error: route.error.clone(),
                around,
            });
        }
        for place in &self.hir.places {
            let around = self.around(&place.around);
            self.out.places.push(hir::Area { path: place.path.clone(), around });
        }
        for service in &self.hir.services {
            let func = self.func(service.func);
            self.out.protos[func as usize].owns = true;
            self.out.protos[func as usize].name = self.hir.funcs[service.func as usize].name.clone();
            self.out.services.push(hir::Service { func, ..service.clone() });
        }
        for job in &self.hir.jobs {
            let func = self.func(job.func);
            self.out.protos[func as usize].owns = true;
            self.out.protos[func as usize].name = self.hir.funcs[job.func as usize].name.clone();
            self.out.jobs.push(hir::Job { func, ..job.clone() });
        }
        for rules in &self.hir.rules {
            let checks = rules.checks.iter().map(|func| self.func(*func)).collect::<Vec<_>>();
            for func in &checks {
                self.out.protos[*func as usize].owns = true;
            }
            self.out.rules.push(Rules { checks, ..rules.clone() });
        }
        if !self.hir.routes.is_empty() || !self.hir.places.is_empty() {
            let next = self.small(1, 2, |d| Op::WebNext { d, req: 0, id: 1 });
            let inner = self.small(0, 1, |d| Op::WebInner { d, id: 0 });
            self.out.nexts = (next, inner);
        }
        while let Some((proto, job)) = self.queue.pop() {
            self.function(proto, job);
            if let Some(error) = self.error.take() {
                return Err(error);
            }
        }
        // The statements of the program run once. In a function `par_map` can run inside of `par_map`.
        self.out.deep |= self.out.protos.iter().skip(1).any(|p| p.does.maps);
        if !self.out.verify() {
            self.broken("instructions that do not hold together");
        }
        self.error.map_or(Ok(self.out), Err)
    }

    /// The same, with the functions of the code. Their registers are filled from outside, so they are always cleared.
    fn around(&mut self, around: &hir::Around) -> hir::Around {
        let mut out = around.clone();
        for hook in out.hooks_mut() {
            hook.func = self.func(hook.func);
            self.out.protos[hook.func as usize].owns = true;
        }
        out
    }

    /// A function of one instruction that gives what this one puts into register 0.
    fn small(&mut self, params: u32, regs: usize, op: impl Fn(R) -> Op) -> u32 {
        let proto = self.proto(params, true);
        let start = self.out.ops.len();
        self.out.ops.extend([op(0), Op::Ret(0)]);
        self.out.spans.extend([Span::default(); 2]);
        let made = &mut self.out.protos[proto as usize];
        (made.start, made.regs) = (start, regs);
        made.does = Does { host: true, unknown: true, tries: true, ..Does::default() };
        proto
    }

    // Functions

    fn proto(&mut self, params: u32, owns: bool) -> u32 {
        self.out.protos.push(Proto { params: params as usize, owns, ..Proto::default() });
        self.out.protos.len() as u32 - 1
    }

    fn func(&mut self, index: u32) -> u32 {
        let hir = self.hir;
        let Some(func) = hir.funcs.get(index as usize) else {
            self.broken("a function that is not there");
            return 0;
        };
        if let Some(proto) = self.funcs[index as usize] {
            return proto;
        }
        let proto = self.proto(func.params, false);
        self.funcs[index as usize] = Some(proto);
        self.queue.push((proto, Job::Func(func)));
        proto
    }

    fn function(&mut self, proto: u32, job: Job<'e>) {
        let (slots, mut info) = match &job {
            Job::Func(f) => (f.slots, Info::of_func(f)),
            Job::Lambda(l, _, _) => (l.slots, Info::of_lambda(l)),
        };
        // A parameter comes as a whole.
        if let Job::Lambda(l, _, _) = &job {
            info.fields[..l.params as usize].fill(None);
        }
        if slots as usize > MAX_REGS {
            return self.too_big();
        }
        self.out.protos[proto as usize].start = self.out.ops.len();
        self.does = Does { light: true, ..Does::default() };
        self.owns = false;
        self.next = slots as usize;
        self.regs = self.next;
        self.grows = info.grows.clone();
        self.bound.clear();
        self.live.clear();
        self.left.clear();
        self.slot_meta.clear();
        self.vars.clear();
        if self.debug {
            match &job {
                Job::Func(f) => {
                    self.fn_name = if f.name.is_empty() { "<main>".to_string() } else { f.name.clone() };
                    for info in &f.slot_names {
                        self.slot_meta.insert(info.slot, (info.name.clone(), info.ty.clone()));
                    }
                    for slot in 0..f.params {
                        if let Some((name, ty)) = self.slot_meta.get(&slot).cloned() {
                            self.vars.push((slot as R, name, ty));
                        }
                    }
                }
                Job::Lambda(l, _, cap_meta) => {
                    self.fn_name = "<lambda>".to_string();
                    for info in &l.slot_names {
                        self.slot_meta.insert(info.slot, (info.name.clone(), info.ty.clone()));
                    }
                    for slot in 0..l.params {
                        if let Some((name, ty)) = self.slot_meta.get(&slot).cloned() {
                            self.vars.push((slot as R, name, ty));
                        }
                    }
                    for (i, (name, ty)) in cap_meta.iter().enumerate() {
                        let slot = l.params + i as u32;
                        self.slot_meta.insert(slot, (name.clone(), ty.clone()));
                        self.vars.push((slot as R, name.clone(), ty.clone()));
                    }
                }
            }
            self.out.protos[proto as usize].name = self.fn_name.clone();
        }
        let split = self.split(&info);
        self.scope = Scope { map: (0..slots as R).collect(), split, place: None, info, exit: Exit::Ret, trys: 0, loops: vec![] };
        match job {
            Job::Lambda(l, span, _) => {
                self.span = span;
                if self.debug {
                    self.emit_stop(span);
                }
                self.go(&l.body, Dst::Ret);
            }
            Job::Func(f) => {
                self.span = f.span;
                self.contracts(&f.requires, "R006", "requires", &f.name);
                if f.ensures.is_empty() {
                    self.go(&f.body, Dst::Ret);
                } else {
                    let result = f.result_slot as R;
                    self.scope.exit = Exit::Jump { result, jumps: vec![], bound: 0, live: 0 };
                    self.go(&f.body, Dst::Reg(result));
                    if let Exit::Jump { jumps, .. } = replace(&mut self.scope.exit, Exit::Ret) {
                        self.land(jumps);
                    }
                    self.contracts(&f.ensures, "R007", "ensures", &f.name);
                    self.emit(Op::Ret(result));
                }
            }
        }
        let does = std::mem::take(&mut self.does);
        let p = &mut self.out.protos[proto as usize];
        p.regs = self.regs;
        p.does = does;
        p.owns |= self.owns;
    }

    fn contracts(&mut self, conditions: &'e [Expr], code: &'static str, word: &str, name: &str) {
        for (i, e) in conditions.iter().enumerate() {
            let which = if conditions.len() > 1 { format!("{word} {}", i + 1) } else { word.to_string() };
            self.check(e, None, code, format!("{which} of {name} does not hold"));
        }
    }

    // Instructions and registers

    fn emit(&mut self, op: Op) -> usize {
        match op {
            Op::Call { func, .. } => {
                self.does.calls.push(func);
                self.does.light = false;
            }
            Op::CallValue { .. } | Op::ParMap { .. } => {
                self.does.maps |= matches!(op, Op::ParMap { .. });
                self.does.unknown = true;
                self.does.light = false;
            }
            Op::Try { .. } => self.does.tries = true,
            Op::Host { call, .. } => {
                let effect = self.out.calls[call as usize].builtin.effect;
                self.does.writes |= matches!(effect, Effect::Write | Effect::Exec);
                self.does.host = true;
                self.does.light = false;
                self.does.alone |= !crate::beside::only_looks(self.out.calls[call as usize].builtin.name);
            }
            Op::Shared { .. }
            | Op::Later { .. }
            | Op::CacheGet { .. }
            | Op::CachePut { .. }
            | Op::CacheForget { .. }
            | Op::WebServe { .. }
            | Op::WebAsk { .. }
            | Op::WebUse { .. }
            | Op::WebTick { .. }
            | Op::WebAllowOrigin { .. }
            | Op::ServiceRun { .. }
            | Op::WsRecv { .. }
            | Op::WsSend { .. }
            | Op::WsJoin { .. }
            | Op::WsLeave { .. }
            | Op::WsBroadcast { .. }
            | Op::WsClose { .. }
            | Op::Begin { .. }
            | Op::End { .. } => self.does.alone = true,
            Op::Foreign { .. } => {
                self.does.alone = true;
                self.does.writes = true;
                self.does.light = false;
            }
            Op::Pure { .. } | Op::Html { .. } | Op::Change { .. } | Op::Combine { .. } | Op::Loop { .. } | Op::NextInt { .. } => {
                self.does.light = false
            }
            Op::NextItem { .. } | Op::NextPair { .. } | Op::NextChar { .. } => self.does.light = false,
            _ => {}
        }
        self.out.ops.push(op);
        self.out.spans.push(self.span);
        self.out.ops.len() - 1
    }

    fn here(&self) -> u32 {
        self.out.ops.len() as u32
    }

    /// The jumps go to the next instruction.
    fn land(&mut self, jumps: impl IntoIterator<Item = usize>) {
        let here = self.here();
        for at in jumps {
            if let Some(to) = self.out.ops[at].target() {
                *to = here;
            }
        }
    }

    fn jump(&mut self) -> usize {
        self.emit(Op::Jump { to: 0 })
    }

    fn temp(&mut self) -> R {
        if self.next >= MAX_REGS {
            self.too_big();
            return 0;
        }
        let reg = self.next;
        self.next += 1;
        self.regs = self.regs.max(self.next);
        if self.grows.len() < self.next {
            self.grows.resize(self.next, false);
        }
        self.grows[reg] = false;
        reg as R
    }

    fn too_big(&mut self) {
        self.error = Some(Error { span: Some(self.span), ..Error::new("R009", "this function is too big, divide it") });
    }

    fn broken(&mut self, what: &str) {
        self.error = Some(Error { span: Some(self.span), ..Error::new("R009", format!("a mistake of tanda itself: {what}")) });
    }

    /// Not for a variable that is held field by field, whose register nothing writes, and not for one of a loop over positions, whose register
    /// has the position. `info.rs` finds both, so a new kind of node that reads a slot has to be known in `Info::walk`.
    fn reg(&self, slot: u32) -> R {
        debug_assert!(self.scope.split.get(slot as usize).is_none_or(Vec::is_empty), "variable {slot} is held field by field");
        debug_assert!(self.scope.place.is_none_or(|(place, ..)| place != slot), "variable {slot} is a position");
        self.scope.map[slot as usize]
    }

    fn emit_stop(&mut self, span: Span) {
        if !self.debug {
            return;
        }
        let Some(source) = self.source else {
            return;
        };
        if span.start == 0 && span.end == 0 {
            return;
        }
        // `source` is the program itself. The files that it uses lie behind it, and a debugger steps over them.
        if span.start as usize > source.len() {
            return;
        }
        let (line, col) = span.place(source);
        let id = self.out.stops.len() as u32;
        self.out.stops.push(StopInfo { span, line, col, func: self.fn_name.clone(), vars: self.vars.clone() });
        let saved = replace(&mut self.span, span);
        self.emit(Op::Stop(id));
        self.span = saved;
    }

    fn declare_var(&mut self, slot: u32, reg: R) {
        if !self.debug {
            return;
        }
        if let Some((name, ty)) = self.slot_meta.get(&slot).cloned() {
            self.vars.push((reg, name, ty));
        }
    }

    /// Registers for the fields of the variables that are held field by field. They stay for the whole function.
    fn split(&mut self, info: &Info) -> Vec<Vec<(u32, R)>> {
        if self.debug {
            return vec![vec![]; info.fields.len()];
        }
        let fields = |fields: &Option<Vec<u32>>| fields.iter().flatten().map(|field| (*field, self.temp())).collect();
        info.fields.iter().map(fields).collect()
    }

    /// The register of `e`, when it is a field of a variable that is held field by field. Nothing changes it while the variable lives.
    fn part(&self, e: &Expr) -> Option<R> {
        let ExprKind::Field(of, field) = &e.kind else { return None };
        let ExprKind::Local(slot) = of.kind else { return None };
        self.scope.split.get(slot as usize)?.iter().find(|(f, _)| f == field).map(|(_, reg)| *reg)
    }

    fn done(&mut self, o: Operand, ty: &Type) {
        if o.temp && heap(ty) {
            self.emit(Op::Clear(o.reg));
        }
    }

    fn constant(&mut self, value: &Value, d: R) {
        let op = match value {
            Value::Unit => Op::Unit(d),
            Value::Bool(b) => Op::Bool(d, *b),
            Value::Int(i) if i32::try_from(*i).is_ok() => Op::Int(d, *i as i32),
            _ => Op::Const(d, self.add_const(value.clone())),
        };
        self.emit(op);
    }

    fn add_const(&mut self, value: Value) -> u32 {
        self.out.consts.push(value);
        self.out.consts.len() as u32 - 1
    }

    fn float(&mut self, x: f64) -> u32 {
        self.out.floats.push(x);
        self.out.floats.len() as u32 - 1
    }

    /// Clears the variables from this one on. They stay in scope: the block that has them ends elsewhere.
    fn clear(&mut self, from: usize) {
        for i in from..self.bound.len() {
            self.emit(Op::Clear(self.bound[i]));
        }
    }

    /// Lets go of what is ready from this one on. It stays there for the code after the jump.
    fn drop_live(&mut self, from: usize) {
        for i in from..self.live.len() {
            self.emit(Op::Clear(self.live[i]));
        }
    }

    /// This register has its value, and other parts run before the value is used.
    fn hold(&mut self, reg: R, ty: &Type) {
        if heap(ty) {
            self.live.push(reg);
            self.left.push(reg);
        }
    }

    /// The registers from `next` on are free again.
    fn release(&mut self, next: usize, live: usize) {
        self.next = next;
        self.live.truncate(live);
    }

    fn bind(&mut self, reg: R) {
        self.bound.push(reg);
        self.left.push(reg);
    }

    fn unbind(&mut self, from: usize) {
        self.clear(from);
        self.bound.truncate(from);
    }

    fn end_trys(&mut self, inside: u32) {
        for _ in inside..self.scope.trys {
            self.emit(Op::EndTry);
        }
    }

    /// Keeps to the limit for types inside of each other.
    fn shallow(&mut self, ty: &Type) {
        if let Some((most, known)) = &mut self.levels {
            if levels(ty, known) > *most {
                let why = format!("a type with more than {most} levels inside of each other");
                self.error = Some(Error { span: Some(self.span), ..Error::new("R009", why) });
            }
        }
    }

    // Expressions

    /// Runs `e` and puts its value there.
    fn go(&mut self, e: &'e Expr, dst: Dst) {
        let (span, mark, live) = (replace(&mut self.span, e.span), self.next, self.live.len());
        self.out.deep |= e.ty == Type::Json;
        self.owns |= heap(&e.ty);
        self.shallow(&e.ty);
        self.expr(e, dst);
        self.release(mark, live);
        self.span = span;
    }

    /// Runs `e` for an instruction that reads its value after `later` has run.
    fn operand(&mut self, e: &'e Expr, later: &[&'e Expr]) -> Operand {
        if let Some(reg) = self.part(e) {
            return Operand { reg, temp: false };
        }
        if let ExprKind::Local(slot) = e.kind {
            let reg = self.reg(slot);
            if !self.grows[reg as usize] && self.stays(e, slot, later) {
                return Operand { reg, temp: false };
            }
        }
        let reg = self.temp();
        self.go(e, Dst::Reg(reg));
        self.hold(reg, &e.ty);
        Operand { reg, temp: true }
    }

    /// Whether the variable that `e` reads still has this value after `later` has run.
    fn stays(&self, e: &Expr, slot: u32, later: &[&Expr]) -> bool {
        let info = &self.scope.info;
        let last = info.last[slot as usize];
        !info.changed[slot as usize] && (last.is_null() || std::ptr::eq(last, e)) || !later.iter().any(|l| info.disturbs(l, slot))
    }

    /// `e` is the variable that lives in this register, and it can be changed there after `later` has run.
    fn in_place(&self, e: &Expr, d: R, later: &[&Expr]) -> bool {
        matches!(e.kind, ExprKind::Local(slot) if self.reg(slot) == d && self.stays(e, slot, later))
    }

    fn operands(&mut self, exprs: &[&'e Expr]) -> Vec<Operand> {
        (0..exprs.len()).map(|i| self.operand(exprs[i], &exprs[i + 1..])).collect()
    }

    /// Runs them into registers that follow each other, which own the values.
    fn window(&mut self, exprs: &'e [Expr]) -> R {
        let start = self.next as R;
        for e in exprs {
            let t = self.temp();
            self.go(e, Dst::Reg(t));
            self.hold(t, &e.ty);
        }
        start
    }

    fn local(&mut self, e: &'e Expr, slot: u32, d: R) {
        let reg = self.reg(slot);
        let info = &self.scope.info;
        let last = !self.debug && (std::ptr::eq(info.last[slot as usize], e) || info.replaced.contains(&(e as *const _)));
        self.load(d, reg, !last);
    }

    fn load(&mut self, d: R, from: R, keep: bool) {
        if d != from {
            self.emit(match (self.grows[from as usize], keep) {
                (true, _) => Op::Text(d, from),
                (false, true) => Op::Copy(d, from),
                (false, false) => Op::Move(d, from),
            });
        }
    }

    fn unit(&mut self, dst: Dst) {
        match dst {
            Dst::None => {}
            Dst::Reg(d) => {
                self.emit(Op::Unit(d));
            }
            Dst::Ret => {
                let t = self.temp();
                self.emit(Op::Unit(t));
                self.emit(Op::Ret(t));
            }
        }
    }

    fn expr(&mut self, e: &'e Expr, dst: Dst) {
        match &e.kind {
            ExprKind::Block { items, value } => {
                let from = self.bound.len();
                let vars_from = self.vars.len();
                let (last, first) = match items.split_last() {
                    Some((last, first)) if *value => (Some(last), first),
                    _ => (None, &items[..]),
                };
                first.iter().for_each(|item| {
                    if self.debug {
                        self.emit_stop(item.span);
                    }
                    self.go(item, Dst::None);
                });
                match last {
                    Some(last) => {
                        if self.debug {
                            self.emit_stop(last.span);
                        }
                        self.go(last, dst);
                    }
                    None => self.unit(dst),
                }
                if dst == Dst::Ret {
                    self.bound.truncate(from);
                } else {
                    self.unbind(from);
                }
                self.vars.truncate(vars_from);
            }
            ExprKind::Let { pat, value } => {
                match pat {
                    Pat::Any => self.go(value, Dst::None),
                    Pat::Bind(slot) if !self.scope.split[*slot as usize].is_empty() => self.fields(*slot, value),
                    Pat::Bind(slot) => {
                        let reg = self.reg(*slot);
                        self.go(value, Dst::Reg(reg));
                        if heap(&value.ty) {
                            self.bind(reg);
                        }
                        self.declare_var(*slot, reg);
                    }
                    _ => {
                        let o = self.operand(value, &[]);
                        let mut never = vec![];
                        self.test(pat, o.reg, &mut never);
                        self.land(never);
                        self.done(o, &value.ty);
                    }
                }
                self.unit(dst);
            }
            ExprKind::Assign { place, op, value } => {
                self.assign(place, *op, value);
                self.unit(dst);
            }
            ExprKind::If(cond, yes, no) => {
                let mut skip = vec![];
                self.cond(cond, false, &mut skip);
                match no {
                    Some(no) => {
                        self.go(yes, dst);
                        let end = (dst != Dst::Ret && yes.ty != Type::Never).then(|| self.jump());
                        self.land(skip);
                        self.go(no, dst);
                        self.land(end);
                    }
                    None => {
                        self.go(yes, Dst::None);
                        self.land(skip);
                        self.unit(dst);
                    }
                }
            }
            ExprKind::Match { value, arms } => self.matches(value, arms, dst),
            ExprKind::While(cond, body) => {
                let top = self.here();
                let mut out = vec![];
                self.cond(cond, false, &mut out);
                self.enter(Next::Back(top));
                self.go(body, Dst::None);
                self.emit(Op::Loop { to: top });
                out.extend(self.leave().0);
                self.land(out);
                self.unit(dst);
            }
            ExprKind::For { pat, iter, body } => self.for_each(pat, iter, body, dst),
            ExprKind::Break(depth) | ExprKind::Continue(depth) => {
                let goes_on = matches!(e.kind, ExprKind::Continue(_));
                let Some(to) = self.scope.loops.len().checked_sub(*depth as usize + 1) else { return self.broken("no loop here") };
                let around = &self.scope.loops[to];
                let (trys, bound, live, whole) = (around.trys, around.bound, around.live, around.span);
                let back = match around.next {
                    Next::Back(top) if goes_on => Some(top),
                    _ => None,
                };
                self.end_trys(trys);
                self.clear(bound);
                self.drop_live(live);
                let span = replace(&mut self.span, whole);
                let at = self.emit(back.map_or(Op::Jump { to: 0 }, |to| Op::Loop { to }));
                self.span = span;
                let around = &mut self.scope.loops[to];
                match &mut around.next {
                    _ if back.is_some() => {}
                    Next::Jumps(jumps) if goes_on => jumps.push(at),
                    _ => around.breaks.push(at),
                }
            }
            ExprKind::Return(value) => match (&self.scope.exit, value) {
                (Exit::Ret, Some(value)) if self.scope.trys == 0 => self.go(value, Dst::Ret),
                (Exit::Ret, Some(value)) => {
                    let o = self.operand(value, &[]);
                    self.end_trys(0);
                    self.emit(Op::Ret(o.reg));
                }
                (Exit::Ret, None) => {
                    self.end_trys(0);
                    self.unit(Dst::Ret);
                }
                (Exit::Jump { result, .. }, value) => {
                    let d = Dst::Reg(*result);
                    match value {
                        Some(value) => self.go(value, d),
                        None => self.unit(d),
                    }
                    self.exit();
                }
            },
            ExprKind::Try(body) => {
                let d = match dst {
                    Dst::Reg(d) => d,
                    _ => self.temp(),
                };
                let t = self.temp();
                let at = self.emit(Op::Try { d, to: 0 });
                self.scope.trys += 1;
                let from = self.left.len();
                self.go(body, Dst::Reg(t));
                self.scope.trys -= 1;
                self.emit(Op::EndTry);
                self.emit(Op::Wrap { how: Wrap::Ok, d, a: t });
                // An error lets go of what it found on its way, also for a `try` around this one.
                let mut left = self.left[from..].to_vec();
                left.sort_unstable();
                left.dedup();
                let end = (!left.is_empty()).then(|| self.jump());
                self.land([at]);
                for reg in &left {
                    self.emit(Op::Clear(*reg));
                }
                self.land(end);
                self.left.truncate(from);
                self.left.extend(left);
                match dst {
                    Dst::Reg(_) => {}
                    Dst::None => drop(self.emit(Op::Clear(d))),
                    Dst::Ret => drop(self.emit(Op::Ret(d))),
                }
            }
            ExprKind::Assert { cond, msg, text } => {
                self.check(cond, msg.as_deref(), "R005", text.to_string());
                self.unit(dst);
            }
            kind => match dst {
                Dst::Reg(d) => self.value(e, d),
                Dst::None if matches!(kind, ExprKind::Const(_) | ExprKind::Local(_) | ExprKind::FuncRef(_)) => {}
                Dst::None if self.effect(e) => {}
                Dst::None => {
                    let t = self.temp();
                    self.value(e, t);
                    self.done(Operand { reg: t, temp: true }, &e.ty);
                }
                Dst::Ret => {
                    let o = self.operand(e, &[]);
                    self.emit(Op::Ret(o.reg));
                }
            },
        }
    }

    /// `let slot = value` for a variable that is held field by field: reads the fields that are used and lets go of the record.
    fn fields(&mut self, slot: u32, value: &'e Expr) {
        let Type::Record(shape) = &value.ty else { return self.broken("fields of something else") };
        let parts = self.scope.split[slot as usize].clone();
        match &value.kind {
            // Straight out of the list, so that not even for a moment somebody else has the record.
            ExprKind::Index(a, i) if matches!(a.ty, Type::List(_)) && i.ty == Type::Int => {
                let (span, mark, live) = (replace(&mut self.span, value.span), self.next, self.live.len());
                self.shallow(&value.ty);
                let (oa, oi) = (self.operand(a, &[i]), self.operand(i, &[]));
                for (field, d) in &parts {
                    self.emit(Op::ItemField { d: *d, a: oa.reg, i: oi.reg, field: *field as u16 });
                }
                self.done(oa, &a.ty);
                self.done(oi, &i.ty);
                self.release(mark, live);
                self.span = span;
            }
            _ => {
                let o = self.operand(value, &[]);
                for (field, d) in &parts {
                    self.emit(Op::Field { d: *d, a: o.reg, i: *field as u16 });
                }
                self.done(o, &value.ty);
            }
        }
        for (field, reg) in parts {
            if shape.fields.get(field as usize).is_none_or(|(_, ty)| heap(ty)) {
                self.owns = true;
                self.bind(reg);
            }
        }
    }

    /// To the end of a function whose result is in its register.
    fn exit(&mut self) {
        self.end_trys(0);
        if let Exit::Jump { bound, live, .. } = self.scope.exit {
            self.clear(bound);
            self.drop_live(live);
        }
        let at = self.jump();
        if let Exit::Jump { jumps, .. } = &mut self.scope.exit {
            jumps.push(at);
        }
    }

    fn value(&mut self, e: &'e Expr, d: R) {
        match &e.kind {
            ExprKind::Const(value) => self.constant(value, d),
            ExprKind::Local(slot) => self.local(e, *slot, d),
            ExprKind::Take(place) => {
                let keep = self.debug || self.scope.info.kept.contains(&(place as *const _));
                let slot = self.reg(place.slot);
                if place.path.is_empty() {
                    return self.load(d, slot, keep);
                }
                let (path, used) = self.path(place, &[]);
                self.out.sets.push(SetCode { path, op: None, json: None, takes: !keep });
                let span = replace(&mut self.span, place.span);
                self.emit(Op::Take { d, slot, path: self.out.sets.len() as u32 - 1 });
                self.span = span;
                used.into_iter().for_each(|(o, e)| self.done(o, &e.ty));
            }
            ExprKind::FuncRef(index) => {
                let func = self.func(*index);
                self.out.protos[func as usize].owns = true;
                let k = self.add_const(Value::Func(Arc::new(Closure { func, captures: vec![] })));
                self.emit(Op::Const(d, k));
            }
            ExprKind::Unary(UnOp::Not, _) => self.boolean(e, d),
            ExprKind::Unary(UnOp::Neg, a) => {
                let o = self.operand(a, &[]);
                self.emit(if a.ty == Type::Float { Op::NegFloat(d, o.reg) } else { Op::NegInt(d, o.reg) });
            }
            ExprKind::Binary(op, a, b) => self.binary(e, *op, a, b, d),
            ExprKind::IntToFloat(a) => match a.kind {
                ExprKind::Const(Value::Int(i)) => self.constant(&Value::Float(i as f64), d),
                _ => {
                    let o = self.operand(a, &[]);
                    self.emit(Op::ToFloat(d, o.reg));
                }
            },
            ExprKind::RangeToList(a) => {
                let o = self.operand(a, &[]);
                self.emit(Op::RangeToList(d, o.reg));
                self.emit(Op::Cost(d));
            }
            ExprKind::ToJson(a) => {
                let counts = !matches!(a.kind, ExprKind::Const(_));
                if matches!(a.ty, Type::Json | Type::Int | Type::Str | Type::Bool | Type::Never) {
                    self.go(a, Dst::Reg(d));
                    if a.ty == Type::Str && counts {
                        self.emit(Op::Cost(d));
                    }
                    return;
                }
                let t = self.temp();
                self.go(a, Dst::Reg(t));
                self.emit(match is_json(&a.ty) {
                    Some(false) => Op::Move(d, t),
                    kind => Op::ToJson { d, a: t, convert: kind.is_none() },
                });
                if counts {
                    self.emit(Op::Cost(d));
                }
            }
            ExprKind::Call(func, args) => {
                let func = self.func(*func);
                let start = self.window(args);
                self.out.protos[func as usize].owns |= args.iter().any(|a| heap(&a.ty));
                self.emit(Op::Call { d, start, func });
            }
            ExprKind::CallValue(f, args) => {
                let later: Vec<&Expr> = args.iter().collect();
                let o = self.operand(f, &later);
                let start = self.window(args);
                self.emit(Op::CallValue { d, f: o.reg, start });
                self.done(o, &f.ty);
            }
            ExprKind::Builtin { id, types, change, args } => {
                if self.effect(e) {
                    self.emit(Op::Unit(d));
                } else {
                    self.builtin(*id, types, change.as_ref(), args, d);
                }
            }
            ExprKind::Extern(index, args) => self.foreign(*index, args, d),
            ExprKind::Lambda(lambda) => {
                let start = self.next as R;
                let mut cap_meta = vec![];
                for slot in &lambda.captures {
                    let t = self.temp();
                    let reg = self.reg(*slot);
                    self.load(t, reg, true);
                    if self.debug {
                        let meta = self.slot_meta.get(slot).cloned().unwrap_or_else(|| (format!("_{slot}"), Type::Unit));
                        cap_meta.push(meta);
                    }
                }
                let func = self.proto(lambda.params, true);
                self.queue.push((func, Job::Lambda(lambda, e.span, cap_meta)));
                self.out.lambdas.push((func, lambda.captures.len()));
                self.emit(Op::Closure { d, start, kind: self.out.lambdas.len() as u32 - 1 });
            }
            ExprKind::List(items) if items.len() > 64 => {
                let (list, item) = (self.temp(), self.temp());
                self.emit(Op::NewList(list));
                self.hold(list, &e.ty);
                for e in items {
                    self.go(e, Dst::Reg(item));
                    self.emit(Op::Push(list, item));
                }
                self.emit(Op::Move(d, list));
            }
            ExprKind::List(items) => {
                let start = self.window(items);
                self.emit(Op::List { d, start, n: items.len() as u16 });
            }
            ExprKind::Map(pairs) => {
                let map = self.temp();
                self.emit(Op::NewMap(map));
                self.hold(map, &e.ty);
                let live = self.live.len();
                for (k, v) in pairs {
                    let key = self.operand(k, &[v]);
                    let t = self.temp();
                    self.go(v, Dst::Reg(t));
                    self.emit(Op::Insert { map, k: key.reg, v: t });
                    self.done(key, &k.ty);
                    self.release(map as usize + 1, live);
                }
                self.emit(Op::Move(d, map));
            }
            ExprKind::Tuple(items) => {
                let start = self.window(items);
                self.emit(Op::Tuple { d, start, n: items.len() as u16 });
            }
            ExprKind::Record(items) => {
                let Type::Record(fields) = &e.ty else { return self.broken("a record without its type") };
                let shape = self.shape(fields);
                let start = self.window(items);
                self.emit(Op::Record { d, start, shape });
            }
            ExprKind::Update { base, fields } => {
                let later: Vec<&Expr> = fields.iter().map(|(_, value)| value).collect();
                let t = if self.in_place(base, d, &later) { d } else { self.temp() };
                self.go(base, Dst::Reg(t));
                if t != d {
                    self.hold(t, &base.ty);
                }
                let mut values = vec![];
                for (i, value) in fields {
                    let v = self.temp();
                    self.go(value, Dst::Reg(v));
                    self.hold(v, &value.ty);
                    values.push((*i as u16, v));
                }
                for (i, v) in values {
                    self.emit(Op::SetField { a: t, i, v });
                }
                self.load(d, t, false);
            }
            ExprKind::Variant(variant, args) => self.variant(&e.ty, *variant, args, d),
            ExprKind::Range { from, to, inclusive } => {
                let (a, b) = (self.operand(from, &[to]), self.operand(to, &[]));
                self.emit(Op::Range { d, a: a.reg, b: b.reg, inclusive: *inclusive });
            }
            ExprKind::Field(a, i) => {
                if let Some(reg) = self.part(e) {
                    return self.load(d, reg, true);
                }
                if let (ExprKind::Local(slot), Some((place, list, at))) = (&a.kind, self.scope.place) {
                    if *slot == place {
                        self.emit(Op::ItemField { d, a: list, i: at, field: *i as u16 });
                        return;
                    }
                }
                // A field of an item of a list is read where it is.
                if let (ExprKind::Index(list, at), Type::Record(_)) = (&a.kind, &a.ty) {
                    if matches!(list.ty, Type::List(_)) && at.ty == Type::Int {
                        let span = replace(&mut self.span, a.span);
                        self.shallow(&a.ty);
                        let (ol, oa) = (self.operand(list, &[at]), self.operand(at, &[]));
                        self.emit(Op::ItemField { d, a: ol.reg, i: oa.reg, field: *i as u16 });
                        self.done(ol, &list.ty);
                        self.done(oa, &at.ty);
                        self.span = span;
                        return;
                    }
                }
                let o = self.operand(a, &[]);
                self.emit(Op::Field { d, a: o.reg, i: *i as u16 });
                self.done(o, &a.ty);
            }
            ExprKind::JsonField(a, name) => {
                let o = self.operand(a, &[]);
                self.out.keys.push(Key(Value::Str(name.clone())));
                self.emit(Op::JsonField { d, a: o.reg, key: self.out.keys.len() as u32 - 1 });
                self.done(o, &a.ty);
            }
            ExprKind::Index(a, i) | ExprKind::Slice(a, i) => {
                let (oa, oi) = (self.operand(a, &[i]), self.operand(i, &[]));
                let (a_reg, i_reg) = (oa.reg, oi.reg);
                self.emit(match e.kind {
                    ExprKind::Index(..) => Op::Index { d, a: a_reg, i: i_reg },
                    _ => Op::Slice { d, a: a_reg, i: i_reg },
                });
                self.done(oa, &a.ty);
                self.done(oi, &i.ty);
            }
            ExprKind::Propagate { value, leaves } => {
                let o = self.operand(value, &[]);
                let empty = if matches!(value.ty, Type::Option(_)) { 0 } else { 1 };
                let good = self.emit(Op::JumpNot { a: o.reg, variant: empty, to: 0 });
                if *leaves {
                    match self.scope.exit {
                        Exit::Ret => {
                            self.end_trys(0);
                            self.emit(Op::Ret(o.reg));
                        }
                        Exit::Jump { result, .. } => {
                            self.load(result, o.reg, !o.temp);
                            self.exit();
                        }
                    }
                } else {
                    self.emit(Op::Empty(o.reg));
                }
                self.land([good]);
                self.emit(Op::Payload { d, a: o.reg, i: 0 });
                self.done(o, &value.ty);
            }
            ExprKind::Interp(parts) => {
                let exprs: Vec<&Expr> = parts.iter().filter_map(|p| if let Part::Value(e, _) = p { Some(e) } else { None }).collect();
                let mut regs = self.operands(&exprs).into_iter();
                let parts = parts.iter().filter_map(|part| match part {
                    Part::Text(text) => Some(PartCode::Text(text.clone())),
                    Part::Value(e, format) => regs.next().map(|o| PartCode::Reg(o.reg, format.clone(), o.temp && heap(&e.ty))),
                });
                let parts = parts.collect();
                self.join(d, parts, Price::Whole);
            }
            _ => self.go(e, Dst::Reg(d)),
        }
    }

    fn join(&mut self, d: R, parts: Vec<PartCode>, price: Price) {
        self.out.parts.push((parts, price));
        self.emit(Op::Join { d, parts: self.out.parts.len() as u32 - 1 });
    }

    /// A text from the parts of a chain of `+`, of which those from `from` on count.
    fn chained(&mut self, d: R, parts: &[&'e Expr], from: usize) {
        let regs = self.operands(parts);
        let parts = regs.iter().zip(parts).map(|(o, e)| match &e.kind {
            ExprKind::Const(Value::Str(text)) => PartCode::Text(text.clone()),
            _ => PartCode::Reg(o.reg, None, o.temp),
        });
        let parts = parts.collect();
        self.join(d, parts, Price::Parts { from });
    }

    fn shape(&mut self, fields: &Arc<Fields>) -> u32 {
        let known = self.shapes.iter().position(|s| std::ptr::eq(*s, Arc::as_ptr(fields)));
        known.unwrap_or_else(|| {
            self.shapes.push(Arc::as_ptr(fields));
            let names = fields.fields.iter().map(|(name, _)| name.clone()).collect();
            self.out.shapes.push(Shape { name: fields.name.clone(), names });
            self.shapes.len() - 1
        }) as u32
    }

    fn variant(&mut self, ty: &Type, variant: u32, args: &'e [Expr], d: R) {
        let how = match (ty, variant) {
            (Type::Option(_), 0) => return self.constant(&Value::None, d),
            (Type::Option(_), _) => Wrap::Some,
            (Type::Result(..), 0) => Wrap::Ok,
            (Type::Result(..), _) => Wrap::Err,
            (Type::Enum(of), _) if args.is_empty() => {
                return self.constant(&Value::Enum(Arc::new(EnumValue { of: of.clone(), variant, args: vec![] })), d)
            }
            (Type::Enum(of), _) => {
                let start = self.window(args);
                self.out.enums.push((of.clone(), variant, args.len()));
                self.emit(Op::Enum { d, start, of: self.out.enums.len() as u32 - 1 });
                return;
            }
            _ => return self.broken("a variant without its type"),
        };
        let a = self.window(args);
        if args.len() != 1 {
            return self.broken("a variant with one value");
        }
        self.emit(Op::Wrap { how, d, a });
    }

    // Operators

    fn binary(&mut self, e: &'e Expr, op: BinOp, a: &'e Expr, b: &'e Expr, d: R) {
        let ty = if a.ty == Type::Never { &b.ty } else { &a.ty };
        match (op, ty) {
            (BinOp::Add, Type::Str | Type::Bytes | Type::List(_)) => {
                // Not `chain(e)`: with a side that never gives a value, `e` has no type of text or list, and would be its own part.
                let mut parts = vec![];
                chain(a, &mut parts);
                chain(b, &mut parts);
                if self.in_place(parts[0], d, &parts[1..]) {
                    return self.append(d, &parts[1..]);
                }
                if *ty == Type::Str {
                    return self.chained(d, &parts, 1);
                }
                let t = self.temp();
                self.go(parts[0], Dst::Reg(t));
                self.hold(t, ty);
                self.append(t, &parts[1..]);
                self.emit(Op::Move(d, t));
            }
            (BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem, _) => {
                // `2 * n` is `n * 2`, which has an instruction of its own.
                let small = matches!(a.kind, ExprKind::Const(Value::Int(k)) if i32::try_from(k).is_ok()) && *ty == Type::Int;
                if matches!(op, BinOp::Add | BinOp::Mul) && (small || float_of(a).is_some()) {
                    let o = self.operand(b, &[]);
                    return self.arithmetic(op, ty, d, o.reg, a);
                }
                let o = self.operand(a, &[b]);
                self.arithmetic(op, ty, d, o.reg, b);
            }
            _ => self.boolean(e, d),
        }
    }

    /// Adds `parts` at the end of the text, list or Bytes in `d`, after all of them have run. Each instruction counts the weight of its part;
    /// a list that is written there with few items weighs nothing.
    fn append(&mut self, d: R, parts: &[&'e Expr]) {
        if let [part] = parts {
            if self.written(d, part) {
                return;
            }
        }
        let mut ready = vec![];
        for (i, part) in parts.iter().enumerate() {
            match &part.kind {
                ExprKind::List(items) if items.len() <= 8 => {
                    let start = self.window(items);
                    ready.push((start, Some(items.len() as R)));
                }
                ExprKind::Const(Value::Str(_)) => ready.push((0, None)),
                // `d` itself, which has changed when its turn comes
                ExprKind::Local(slot) if i > 0 && self.reg(*slot) == d => {
                    let t = self.temp();
                    self.go(part, Dst::Reg(t));
                    self.hold(t, &part.ty);
                    ready.push((t, None));
                }
                _ => {
                    let o = self.operand(part, &parts[i + 1..]);
                    ready.push((o.reg, None));
                }
            }
        }
        for ((reg, items), part) in ready.into_iter().zip(parts) {
            match (items, &part.kind) {
                (Some(n), _) => {
                    for item in reg..reg + n {
                        self.emit(Op::Push(d, item));
                    }
                }
                (None, ExprKind::Const(text @ Value::Str(_))) => {
                    let k = self.add_const(text.clone());
                    self.emit(Op::AppendConst(d, k));
                }
                (None, kind) => {
                    self.emit(if part.ty == Type::Str { Op::Append(d, reg) } else { Op::Extend(d, reg) });
                    // Not the register of a variable, or of a field of one.
                    if !matches!(kind, ExprKind::Local(slot) if self.reg(*slot) == reg) && self.part(part).is_none() {
                        self.emit(Op::Clear(reg));
                    }
                }
            }
        }
    }

    /// `d += html.value(x)` and its relatives, which only views have: the builtin writes at the end of `d`, and no text of its own is made
    /// that would be added and thrown away. False when `e` is something else.
    fn written(&mut self, d: R, e: &'e Expr) -> bool {
        let ExprKind::Builtin { id, types, change: None, args } = &e.kind else { return false };
        let Some(b) = builtins::ALL.get(*id as usize) else { return false };
        let Some(write) = tanda_std::view_writer(b.name) else { return false };
        let span = replace(&mut self.span, e.span);
        let single = match &args[..] {
            [a] => Some(self.operand(a, &[])),
            _ => None,
        };
        let start = single.map_or_else(|| self.window(args), |o| o.reg);
        self.out.calls.push(CallCode {
            builtin: b,
            lib: None,
            write: Some(write),
            cost: builtins::cost(b.name),
            cuts: false,
            types: types.to_vec(),
            args: args.len(),
            path: vec![],
            above: 0,
        });
        let call = self.out.calls.len() as u32 - 1;
        self.emit(Op::Html { d, start, call });
        for (i, a) in args.iter().enumerate() {
            self.done(Operand { reg: start + i as R, temp: single.is_none_or(|o| o.temp) }, &a.ty);
        }
        self.span = span;
        true
    }

    /// `d = a op b` for numbers, where `a` was read already.
    fn arithmetic(&mut self, op: BinOp, ty: &Type, d: R, a: R, b: &'e Expr) {
        if *ty == Type::Int {
            if let ExprKind::Const(Value::Int(k)) = b.kind {
                let k = if op == BinOp::Sub { k.checked_neg() } else { Some(k) };
                if let Some(k) = k.and_then(|k| i32::try_from(k).ok()) {
                    self.emit(match op {
                        BinOp::Add | BinOp::Sub => Op::AddIntK(d, a, k),
                        BinOp::Mul => Op::MulIntK(d, a, k),
                        BinOp::Div => Op::DivIntK(d, a, k),
                        _ => Op::RemIntK(d, a, k),
                    });
                    return;
                }
            }
        }
        if let (Type::Float, Some(k)) = (ty, float_of(b)) {
            // To take a number away is to add the same number with the other sign, bit for bit.
            let op = match op {
                BinOp::Add => Some(Op::AddFloatK(d, a, self.float(k))),
                BinOp::Sub => Some(Op::AddFloatK(d, a, self.float(-k))),
                BinOp::Mul => Some(Op::MulFloatK(d, a, self.float(k))),
                BinOp::Div => Some(Op::DivFloatK(d, a, self.float(k))),
                _ => None,
            };
            if let Some(op) = op {
                self.emit(op);
                return;
            }
        }
        let b = self.operand(b, &[]).reg;
        self.emit(match (op, ty) {
            (BinOp::Add, Type::Int) => Op::AddInt(d, a, b),
            (BinOp::Sub, Type::Int) => Op::SubInt(d, a, b),
            (BinOp::Mul, Type::Int) => Op::MulInt(d, a, b),
            (BinOp::Div, Type::Int) => Op::DivInt(d, a, b),
            (BinOp::Rem, Type::Int) => Op::RemInt(d, a, b),
            (BinOp::Add, _) => Op::AddFloat(d, a, b),
            (BinOp::Sub, _) => Op::SubFloat(d, a, b),
            (BinOp::Mul, _) => Op::MulFloat(d, a, b),
            (BinOp::Div, _) => Op::DivFloat(d, a, b),
            _ => Op::RemFloat(d, a, b),
        });
    }

    fn assign(&mut self, place: &'e Place, op: Option<BinOp>, value: &'e Expr) {
        let slot = self.reg(place.slot);
        if place.path.is_empty() {
            return match (op, &value.ty) {
                (None, _) => self.go(value, Dst::Reg(slot)),
                (Some(BinOp::Add), Type::Str | Type::Bytes | Type::List(_)) => {
                    let mut parts = vec![];
                    chain(value, &mut parts);
                    self.append(slot, &parts);
                }
                (Some(op), ty) => self.arithmetic(op, ty, slot, slot, value),
            };
        }
        // `x.y += a + b` is one chain, like `x += a + b`.
        let mut parts = vec![];
        match (op, &value.ty) {
            (Some(BinOp::Add), Type::Str | Type::Bytes | Type::List(_)) => chain(value, &mut parts),
            _ => parts.push(value),
        }
        let (path, used) = self.path(place, &parts);
        let v = self.temp();
        match (&parts[..], &value.ty) {
            ([_], ty) => {
                self.go(value, Dst::Reg(v));
                if op == Some(BinOp::Add) && matches!(ty, Type::Str | Type::Bytes | Type::List(_)) {
                    self.emit(Op::Cost(v));
                }
            }
            (_, Type::Str) => self.chained(v, &parts, 0),
            (_, ty) => {
                if *ty == Type::Bytes {
                    self.constant(&Value::Bytes(Default::default()), v);
                } else {
                    self.emit(Op::NewList(v));
                }
                self.hold(v, ty);
                self.append(v, &parts);
            }
        }
        let json = (value.ty == Type::Json).then(|| self.scope.info.above(place));
        let span = replace(&mut self.span, place.span);
        match (&path[..], &value.ty) {
            // A number in a record of a list has an instruction of its own.
            (&[StepCode::Index(at), StepCode::Field(field)], Type::Int | Type::Float) if field <= u16::MAX as u32 => {
                self.emit(Op::SetItemField { op, slot, at, field: field as u16, v });
            }
            _ => {
                let takes = matches!((used.last(), place.path.last()), (Some((o, e)), Some(Step::Index(_))) if o.temp && heap(&e.ty));
                self.out.sets.push(SetCode { path, op, json, takes });
                self.emit(Op::Set { slot, v, path: self.out.sets.len() as u32 - 1 });
            }
        }
        self.span = span;
        used.into_iter().for_each(|(o, e)| self.done(o, &e.ty));
    }

    fn path(&mut self, place: &'e Place, later: &[&'e Expr]) -> (Vec<StepCode>, Vec<(Operand, &'e Expr)>) {
        let mut exprs: Vec<&Expr> = indexes(place).collect();
        let n = exprs.len();
        exprs.extend(later);
        let used: Vec<_> = (0..n).map(|i| (self.operand(exprs[i], &exprs[i + 1..]), exprs[i])).collect();
        let mut regs = used.iter().map(|(o, _)| StepCode::Index(o.reg));
        let path = place.path.iter().filter_map(|step| match step {
            Step::Field(i) => Some(StepCode::Field(*i)),
            Step::Index(_) => regs.next(),
        });
        (path.collect(), used)
    }

    // Conditions

    fn boolean(&mut self, e: &'e Expr, d: R) {
        let mut no = vec![];
        self.cond(e, false, &mut no);
        self.emit(Op::Bool(d, true));
        let end = self.jump();
        self.land(no);
        self.emit(Op::Bool(d, false));
        self.land([end]);
    }

    /// Jumps when `e` is `want`, and goes on otherwise.
    fn cond(&mut self, e: &'e Expr, want: bool, jumps: &mut Vec<usize>) {
        let (span, mark, live) = (replace(&mut self.span, e.span), self.next, self.live.len());
        match &e.kind {
            ExprKind::Const(Value::Bool(b)) => {
                if *b == want {
                    jumps.push(self.jump());
                }
            }
            ExprKind::Unary(UnOp::Not, a) => self.cond(a, !want, jumps),
            ExprKind::Block { items, value: true } if items.len() == 1 => self.cond(&items[0], want, jumps),
            ExprKind::Binary(op @ (BinOp::And | BinOp::Or), a, b) => {
                // The value of `a` that decides alone
                let decides = *op == BinOp::Or;
                if want == decides {
                    self.cond(a, want, jumps);
                    self.cond(b, want, jumps);
                } else {
                    let mut skip = vec![];
                    self.cond(a, decides, &mut skip);
                    self.cond(b, want, jumps);
                    self.land(skip);
                }
            }
            ExprKind::Binary(op, a, b) if test_of(*op).is_some() => {
                let test = test_of(*op).unwrap_or(Test::Eq);
                self.compare(if want { test } else { test.not() }, a, b, jumps);
            }
            _ => {
                let a = self.operand(e, &[]).reg;
                jumps.push(self.emit(if want { Op::JumpTrue { a, to: 0 } } else { Op::JumpFalse { a, to: 0 } }));
            }
        }
        self.release(mark, live);
        self.span = span;
    }

    fn compare(&mut self, test: Test, a: &'e Expr, b: &'e Expr, jumps: &mut Vec<usize>) {
        let small = |e: &Expr| match e.kind {
            ExprKind::Const(Value::Int(k)) if e.ty == Type::Int => i32::try_from(k).ok(),
            _ => None,
        };
        if let (Some(k), None) = (small(b), small(a)) {
            let a = self.operand(a, &[]).reg;
            jumps.push(self.emit(jump_k(test, a, k)));
            return;
        }
        if let (Some(k), None) = (small(a), small(b)) {
            let b = self.operand(b, &[]).reg;
            jumps.push(self.emit(jump_k(swap(test), b, k)));
            return;
        }
        if matches!(test, Test::Eq | Test::Ne) && !matches!(a.ty, Type::Int | Type::Float) {
            let sides = match (&a.kind, &b.kind) {
                (_, ExprKind::Const(k)) => Some((a, k)),
                (ExprKind::Const(k), _) => Some((b, k)),
                _ => None,
            };
            // One that weighs something is compared like a variable, which counts it.
            if let Some((e, k)) = sides.filter(|(_, k)| crate::values::weight(k) == 0) {
                let o = self.operand(e, &[]);
                let (a, k, free) = (o.reg, self.add_const(k.clone()), o.temp && heap(&e.ty));
                jumps.push(self.emit(match test {
                    Test::Eq => Op::JumpEqConst { free, a, k, to: 0 },
                    _ => Op::JumpNeConst { free, a, k, to: 0 },
                }));
                return;
            }
        }
        if a.ty == Type::Float && b.ty == Type::Float {
            if let Some(k) = float_of(b) {
                let (a, k) = (self.operand(a, &[]).reg, self.float(k));
                jumps.push(self.emit(Op::JumpFloatK { test, a, k, to: 0 }));
                return;
            }
            if let Some(k) = float_of(a) {
                let (a, k) = (self.operand(b, &[]).reg, self.float(k));
                jumps.push(self.emit(Op::JumpFloatK { test: swap(test), a, k, to: 0 }));
                return;
            }
        }
        let (oa, ob) = (self.operand(a, &[b]), self.operand(b, &[]));
        let free = u8::from(oa.temp && heap(&a.ty)) | u8::from(ob.temp && heap(&b.ty)) << 1;
        let ty = if a.ty == Type::Never { &b.ty } else { &a.ty };
        jumps.push(self.emit(jump(test, ty, oa.reg, ob.reg, free)));
    }

    /// Stops with this error when the condition does not hold. A comparison also tells both sides.
    fn check(&mut self, e: &'e Expr, msg: Option<&'e Expr>, code: &'static str, text: String) {
        let (span, mark, live) = (replace(&mut self.span, e.span), self.next, self.live.len());
        let (mut good, mut sides) = (vec![], None);
        match &e.kind {
            ExprKind::Binary(op, a, b) if test_of(*op).is_some() => {
                // The message runs before the sides are told, and may change or take what they read.
                let later: Vec<&'e Expr> = [&**b].into_iter().chain(msg).collect();
                let (oa, ob) = (self.operand(a, &later), self.operand(b, &later[1..]));
                good.push(self.emit(jump(test_of(*op).unwrap_or(Test::Eq), &a.ty, oa.reg, ob.reg, 0)));
                sides = Some(((oa, &a.ty), (ob, &b.ty)));
            }
            _ => self.cond(e, true, &mut good),
        }
        let msg = msg.map(|m| self.operand(m, &[]).reg);
        self.out.fails.push(FailCode { code, text, sides: sides.map(|((a, _), (b, _))| (a.reg, b.reg)), msg });
        self.emit(Op::Failed(self.out.fails.len() as u32 - 1));
        self.land(good);
        for (o, ty) in sides.into_iter().flat_map(|(a, b)| [a, b]) {
            self.done(o, ty);
        }
        self.release(mark, live);
        self.span = span;
    }

    // Patterns

    fn matches(&mut self, value: &'e Expr, arms: &'e [hir::Arm], dst: Dst) {
        let guards: Vec<&Expr> = arms.iter().filter_map(|arm| arm.guard.as_ref()).collect();
        let live = self.live.len();
        let o = self.operand(value, &guards);
        let mut ends = vec![];
        let mut sure = false;
        for arm in arms {
            let (from, mut no) = (self.bound.len(), vec![]);
            self.test(&arm.pat, o.reg, &mut no);
            if let Some(guard) = &arm.guard {
                self.cond(guard, false, &mut no);
            }
            self.done(o, &value.ty);
            let held = self.live.split_off(live);
            self.go(&arm.body, dst);
            self.live.extend(held);
            if dst == Dst::Ret {
                self.bound.truncate(from);
            } else {
                self.unbind(from);
            }
            sure = no.is_empty();
            if sure {
                break;
            }
            if dst != Dst::Ret && arm.body.ty != Type::Never {
                ends.push(self.jump());
            }
            self.land(no);
        }
        if !sure {
            self.emit(Op::NoArm);
        }
        self.land(ends);
    }

    /// Gives the names of the pattern their values, and jumps when it does not fit.
    fn test(&mut self, pat: &Pat, a: R, no: &mut Vec<usize>) {
        match pat {
            Pat::Any | Pat::Literal(Value::Unit) => {}
            Pat::Bind(slot) => {
                let reg = self.reg(*slot);
                self.emit(Op::Copy(reg, a));
                self.bind(reg);
            }
            Pat::Literal(Value::Int(k)) if i32::try_from(*k).is_ok() => no.push(self.emit(Op::JumpNeK { a, k: *k as i32, to: 0 })),
            Pat::Literal(value) => {
                let k = self.add_const(value.clone());
                no.push(self.emit(Op::JumpNeConst { free: false, a, k, to: 0 }));
            }
            Pat::Range(from, to) => {
                let k = self.add_const(Value::Range(*from, *to));
                no.push(self.emit(Op::JumpOutside { a, k, to: 0 }));
            }
            Pat::Tuple(pats) => {
                for (i, pat) in pats.iter().enumerate() {
                    self.inner(pat, |d| Op::Field { d, a, i: i as u16 }, no);
                }
            }
            Pat::Record(fields) => {
                for (i, pat) in fields {
                    self.inner(pat, |d| Op::Field { d, a, i: *i as u16 }, no);
                }
            }
            Pat::Variant(variant, pats) => {
                no.push(self.emit(Op::JumpNot { a, variant: *variant as u16, to: 0 }));
                for (i, pat) in pats.iter().enumerate() {
                    self.inner(pat, |d| Op::Payload { d, a, i: i as u16 }, no);
                }
            }
            Pat::Or(pats) => {
                let (mut yes, mut last) = (vec![], vec![]);
                for pat in pats {
                    self.land(std::mem::take(&mut last));
                    self.test(pat, a, &mut last);
                    if last.is_empty() {
                        break;
                    }
                    yes.push(self.jump());
                }
                // The jump after the last one goes to the next instruction, so only the failed tests of the last one leave.
                self.land(yes);
                no.extend(last);
            }
        }
    }

    fn inner(&mut self, pat: &Pat, get: impl Fn(R) -> Op, no: &mut Vec<usize>) {
        match pat {
            Pat::Any => {}
            Pat::Bind(slot) => {
                let reg = self.reg(*slot);
                self.emit(get(reg));
                self.bind(reg);
            }
            _ => {
                let t = self.temp();
                self.emit(get(t));
                self.test(pat, t, no);
                self.emit(Op::Clear(t));
                self.next = t as usize;
            }
        }
    }

    // Loops

    fn enter(&mut self, next: Next) {
        let (trys, bound, live) = (self.scope.trys, self.bound.len(), self.live.len());
        self.scope.loops.push(Around { span: self.span, breaks: vec![], next, trys, bound, live });
    }

    /// The jumps of `break`, and those of `continue`.
    fn leave(&mut self) -> (Vec<usize>, Vec<usize>) {
        match self.scope.loops.pop() {
            Some(Around { breaks, next: Next::Jumps(jumps), .. }) => (breaks, jumps),
            Some(Around { breaks, .. }) => (breaks, vec![]),
            None => (vec![], vec![]),
        }
    }

    fn for_each(&mut self, pat: &'e Pat, list: &'e Expr, body: &'e Expr, dst: Dst) {
        let from = self.bound.len();
        let iter = self.over(list, true);
        // The variable is held field by field: the loop goes over the positions and reads the fields at the start of each turn.
        let parts = match pat {
            Pat::Bind(slot) if iter.kind == Kind::Items => self.scope.split[*slot as usize].clone(),
            _ => vec![],
        };
        if let (false, Type::List(item)) = (parts.is_empty(), &list.ty) {
            let iter = self.positions(iter);
            let at = self.temp();
            let iter = self.open(iter);
            for (field, d) in &parts {
                self.emit(Op::ItemField { d: *d, a: iter.state, i: at, field: *field as u16 });
            }
            let owns =
                |field: u32| !matches!(&**item, Type::Record(shape) if shape.fields.get(field as usize).is_some_and(|(_, ty)| !heap(ty)));
            let owners: Vec<R> = parts.iter().filter(|(field, _)| owns(*field)).map(|(_, reg)| *reg).collect();
            // A jump out of a loop around this one, `return` and an error let go of the fields, like those of the item of another loop.
            self.owns |= !owners.is_empty();
            self.live.extend(&owners);
            self.left.extend(&owners);
            self.enter(Next::Jumps(vec![]));
            self.go(body, Dst::None);
            let (breaks, again) = self.leave();
            self.land(again);
            self.close(&iter, at, None);
            self.land(breaks);
            self.end_iter(&iter);
            for reg in owners {
                self.emit(Op::Clear(reg));
            }
            self.unbind(from);
            return self.unit(dst);
        }
        let both = match pat {
            Pat::Tuple(pats) if pats.len() == 2 && iter.kind == Kind::Pairs => Some((&pats[0], &pats[1])),
            _ => None,
        };
        let (first, second) = both.map_or((pat, None), |(k, v)| (k, Some(v)));
        let (a, b) = (self.item(first), second.map(|v| self.item(v)));
        let iter = self.open(iter);
        if iter.kind != Kind::Ints {
            let items = [Some(a), b].into_iter().flatten();
            self.live.extend(items.clone());
            self.left.extend(items);
        }
        self.enter(Next::Jumps(vec![]));
        for (pat, reg) in [Some(first), second].into_iter().flatten().zip([Some(a), b].into_iter().flatten()) {
            if !matches!(pat, Pat::Bind(_) | Pat::Any) {
                let mut never = vec![];
                self.test(pat, reg, &mut never);
                self.land(never);
            }
        }
        self.go(body, Dst::None);
        let (breaks, again) = self.leave();
        self.land(again);
        self.close(&iter, a, b);
        self.land(breaks);
        self.end_iter(&iter);
        for reg in [Some(a), b].into_iter().flatten() {
            if iter.kind != Kind::Ints && !self.bound[from..].contains(&reg) {
                self.emit(Op::Clear(reg));
            }
        }
        self.unbind(from);
        self.unit(dst);
    }

    /// The register that gets each item: that of the variable, when the pattern is only a name.
    fn item(&mut self, pat: &Pat) -> R {
        match pat {
            Pat::Bind(slot) => self.reg(*slot),
            _ => self.temp(),
        }
    }

    /// Runs what a loop goes over. With `lazy` a list made from a range is not made. Otherwise it is, and that is not counted either.
    fn over(&mut self, list: &'e Expr, lazy: bool) -> Iter {
        let (state, position) = (self.temp(), self.temp());
        let list = match &list.kind {
            ExprKind::RangeToList(range) => range,
            _ => list,
        };
        let kind = match (&list.ty, &list.kind) {
            (Type::Range, ExprKind::Range { from, to, inclusive }) if lazy => {
                self.go(from, Dst::Reg(state));
                self.go(to, Dst::Reg(position));
                if *inclusive {
                    self.emit(Op::AddIntK(position, position, 1));
                }
                return Iter { state, kind: Kind::Ints, enter: 0, count: 0 };
            }
            (Type::Range, _) => Kind::Ints,
            (Type::Map(..), _) => Kind::Pairs,
            (Type::Str, _) => Kind::Chars,
            _ => Kind::Items,
        };
        self.go(list, Dst::Reg(state));
        self.hold(state, &list.ty);
        let kind = if kind == Kind::Ints && !lazy {
            let span = replace(&mut self.span, list.span);
            self.emit(Op::RangeToList(state, state));
            self.span = span;
            Kind::Items
        } else {
            kind
        };
        match kind {
            Kind::Ints => self.emit(Op::SplitRange(state)),
            _ => self.emit(Op::Int(position, 0)),
        };
        if list.ty == Type::Json {
            self.emit(Op::CheckList(state));
        }
        Iter { state, kind, enter: 0, count: 0 }
    }

    /// Goes over the positions of a list instead of its items.
    fn positions(&mut self, iter: Iter) -> Iter {
        let (count, end) = (self.temp(), self.temp());
        self.emit(Op::Int(count, 0));
        self.emit(Op::Len(end, iter.state));
        Iter { kind: Kind::Places, count, ..iter }
    }

    /// The same when `f` is written there and only reads fields of its item, which is a record: then no item is shared for it.
    /// `at` is the register that the loop gives to the function, as its last argument.
    fn places(&mut self, iter: Iter, f: &Callee<'e>, list: &Expr, at: R) -> Iter {
        let Callee::Inline(lambda) = f else { return iter };
        let item = (lambda.params as usize).checked_sub(1).and_then(|last| Info::of_lambda(lambda).fields[last].take());
        if iter.kind != Kind::Items || !records(&list.ty) || item.is_none() {
            return iter;
        }
        self.places = Some((at, iter.state));
        self.positions(iter)
    }

    /// The body of the loop begins here.
    fn open(&mut self, iter: Iter) -> Iter {
        Iter { enter: self.jump(), ..iter }
    }

    fn close(&mut self, iter: &Iter, d: R, second: Option<R>) {
        self.land([iter.enter]);
        let (s, to) = (iter.state, iter.enter as u32 + 1);
        match (iter.kind, second) {
            (Kind::Ints, _) => drop(self.emit(Op::NextInt { s, d, to })),
            (Kind::Places, _) => drop(self.emit(Op::NextInt { s: iter.count, d, to })),
            (Kind::Items, _) => drop(self.emit(Op::NextItem { s, d, to })),
            (Kind::Chars, _) => drop(self.emit(Op::NextChar { s, d, to })),
            (Kind::Pairs, Some(v)) => drop(self.emit(Op::NextPair { s, k: d, v, to })),
            // One name for the pair. The two registers are free while this instruction runs.
            (Kind::Pairs, None) => {
                let (k, v) = (self.temp(), self.temp());
                let more = self.emit(Op::NextPair { s, k, v, to: 0 });
                let end = self.jump();
                self.land([more]);
                self.emit(Op::Tuple { d, start: k, n: 2 });
                // The turn was counted by the instruction that gave the pair.
                self.emit(Op::Jump { to });
                self.land([end]);
            }
        }
    }

    fn end_iter(&mut self, iter: &Iter) {
        if iter.kind != Kind::Ints {
            self.emit(Op::Clear(iter.state));
        }
    }

    /// The end of a loop of a builtin. The function may have left the last item where it was.
    fn end_items(&mut self, iter: &Iter, list: &Type, item: R) {
        self.end_iter(iter);
        if iter.kind != Kind::Places && !matches!(list, Type::Range) && !matches!(list, Type::List(ty) if !heap(ty)) {
            self.emit(Op::Clear(item));
        }
    }

    // Functions given to builtins

    fn callee(&mut self, f: &'e Expr) -> Callee<'e> {
        match &f.kind {
            ExprKind::Lambda(lambda) => Callee::Inline(lambda),
            ExprKind::FuncRef(index) => {
                let func = self.func(*index);
                self.out.protos[func as usize].owns = true;
                Callee::Direct(func)
            }
            _ => Callee::Value(self.operand(f, &[])),
        }
    }

    /// `d = f(args)`. The arguments are handed over unless `keep` is set.
    fn apply(&mut self, f: &Callee<'e>, args: &[R], keep: bool, d: R) {
        if let Callee::Inline(lambda) = f {
            return self.inline(lambda, args, keep, d, |me| me.go(&lambda.body, Dst::Reg(d)));
        }
        let mark = self.next;
        let start = self.next as R;
        for arg in args {
            let t = self.temp();
            self.load(t, *arg, keep);
        }
        match f {
            Callee::Direct(func) => self.emit(Op::Call { d, start, func: *func }),
            Callee::Value(o) => self.emit(Op::CallValue { d, f: o.reg, start }),
            Callee::Inline(_) => 0,
        };
        self.next = mark;
    }

    /// Jumps when the function says `want` about this item.
    fn ask(&mut self, f: &Callee<'e>, item: R, keep: bool, want: bool, jumps: &mut Vec<usize>) {
        let t = self.temp();
        match f {
            Callee::Inline(lambda) if !Info::of_lambda(lambda).leaves => {
                self.inline(lambda, &[item], keep, t, |me| me.cond(&lambda.body, want, jumps));
            }
            _ => {
                self.apply(f, &[item], keep, t);
                jumps.push(self.emit(if want { Op::JumpTrue { a: t, to: 0 } } else { Op::JumpFalse { a: t, to: 0 } }));
            }
        }
    }

    /// Compiles something with the names of a lambda in place. What it captures cannot change while it runs, so it reads the variables.
    fn inline(&mut self, lambda: &'e Lambda, args: &[R], keep: bool, result: R, run: impl FnOnce(&mut Self)) {
        if args.len() != lambda.params as usize {
            return self.broken("a lambda with other parameters");
        }
        let (mark, live) = (self.next, self.live.len());
        let mut info = Info::of_lambda(lambda);
        if keep {
            info.last[..args.len()].fill(null());
        }
        // The loop gives the position of an item, and the body reads the fields of the item in the list.
        let place = match self.places.take() {
            Some((at, list)) if args.last() == Some(&at) => Some((args.len() as u32 - 1, list, at)),
            Some(_) => return self.broken("positions for another function"),
            None => None,
        };
        info.fields[..args.len()].fill(None);
        // A position owns nothing.
        self.left.extend(&args[..args.len() - usize::from(place.is_some())]);
        let mut map = args.to_vec();
        map.extend(lambda.captures.iter().map(|slot| self.reg(*slot)));
        for grows in &info.grows[map.len()..lambda.slots as usize] {
            let t = self.temp();
            self.grows[t as usize] = *grows;
            map.push(t);
        }
        let exit = Exit::Jump { result, jumps: vec![], bound: self.bound.len(), live };
        let split = self.split(&info);
        let outer = replace(&mut self.scope, Scope { map, split, place, info, exit, trys: 0, loops: vec![] });
        run(self);
        if let Exit::Jump { jumps, .. } = replace(&mut self.scope, outer).exit {
            self.land(jumps);
        }
        self.release(mark, live);
    }

    // Builtins

    /// Builtins without a value. False when `e` is something else.
    fn effect(&mut self, e: &'e Expr) -> bool {
        let ExprKind::Builtin { id, change, args, .. } = &e.kind else { return false };
        let name = builtins::ALL.get(*id as usize).map_or("", |b| b.name);
        match (name, change, &args[..]) {
            ("print", _, [value]) => {
                let o = self.operand(value, &[]);
                self.emit(Op::Print(o.reg));
                self.done(o, &value.ty);
            }
            ("list.push", Some(Place { slot, path, .. }), [value]) if path.is_empty() => {
                let t = self.temp();
                self.go(value, Dst::Reg(t));
                self.emit(Op::Push(self.reg(*slot), t));
            }
            ("map.insert", Some(Place { slot, path, .. }), [key, value]) if path.is_empty() => {
                let k = self.operand(key, &[value]);
                let v = self.temp();
                self.go(value, Dst::Reg(v));
                self.emit(Op::Insert { map: self.reg(*slot), k: k.reg, v });
                self.done(k, &key.ty);
            }
            ("list.each", _, [list, f]) => {
                let (iter, f) = (self.over(list, true), self.callee(f));
                let (item, t) = (self.temp(), self.temp());
                let iter = self.places(iter, &f, list, item);
                let iter = self.open(iter);
                self.apply(&f, &[item], false, t);
                self.close(&iter, item, None);
                self.emit(Op::Clear(t));
                self.end_iter(&iter);
            }
            _ => return false,
        }
        true
    }

    fn builtin(&mut self, id: u16, types: &[Type], change: Option<&'e Place>, args: &'e [Expr], d: R) {
        let Some(b) = builtins::ALL.get(id as usize) else { return self.broken("a builtin that is not there") };
        if let (Run::Machine, None) = (b.run, change) {
            return self.machine(b.name, args, d);
        }
        match (b.name, args) {
            // These two are one instruction of the processor: the same as the functions of the library do.
            ("int.float" | "float.sqrt", [a]) => {
                let o = self.operand(a, &[]);
                self.emit(if b.name == "int.float" { Op::ToFloat(d, o.reg) } else { Op::Sqrt(d, o.reg) });
                return;
            }
            ("list.len" | "map.len", [a]) => {
                let o = self.operand(a, &[]);
                self.emit(Op::Len(d, o.reg));
                return self.done(o, &a.ty);
            }
            ("map.get", [a, k]) => {
                let (map, key) = (self.operand(a, &[k]), self.operand(k, &[]));
                self.emit(Op::MapGet { d, map: map.reg, k: key.reg });
                self.done(map, &a.ty);
                return self.done(key, &k.ty);
            }
            ("option.or", [Expr { kind: ExprKind::Builtin { id, change: None, args: inner, .. }, .. }, other])
                if builtins::ALL.get(*id as usize).is_some_and(|b| b.name == "map.get") && inner.len() == 2 =>
            {
                let (a, k) = (&inner[0], &inner[1]);
                let (map, key) = (self.operand(a, &[k, other]), self.operand(k, &[other]));
                let or = self.operand(other, &[]);
                self.emit(Op::MapGetOr { d, map: map.reg, k: key.reg, other: or.reg });
                self.done(map, &a.ty);
                self.done(key, &k.ty);
                return self.done(or, &other.ty);
            }
            _ => {}
        }
        let lib = if b.run == Run::Pure { tanda_std::lookup(b.name) } else { None };
        let fits = match lib {
            Some(Lib::Pure(_)) => change.is_none(),
            Some(Lib::Change(_)) => change.is_some(),
            None => b.run == Run::Host && change.is_none(),
        };
        if !fits {
            return self.broken(&format!("the builtin {} cannot be called like this", b.name));
        }
        let later: Vec<&Expr> = args.iter().collect();
        let (path, used) = change.map_or((vec![], vec![]), |place| self.path(place, &later));
        // One argument can be read where it is. More of them have to stand next to each other.
        let single = match (args, change) {
            ([a], None) => Some(self.operand(a, &[])),
            _ => None,
        };
        let start = single.map_or_else(|| self.window(args), |o| o.reg);
        let above = change.map_or(0, |place| self.scope.info.above(place) + 1);
        self.out.calls.push(CallCode {
            builtin: b,
            lib,
            write: None,
            cost: builtins::cost(b.name),
            cuts: builtins::cuts(b.name),
            types: types.to_vec(),
            args: args.len(),
            path,
            above,
        });
        let call = self.out.calls.len() as u32 - 1;
        match change {
            Some(place) => self.emit(Op::Change { d, slot: self.reg(place.slot), start, call }),
            None if b.run == Run::Host => self.emit(Op::Host { d, start, call }),
            None => self.emit(Op::Pure { d, start, call }),
        };
        for (i, a) in args.iter().enumerate() {
            self.done(Operand { reg: start + i as R, temp: single.is_none_or(|o| o.temp) }, &a.ty);
        }
        used.into_iter().for_each(|(o, e)| self.done(o, &e.ty));
    }

    fn foreign(&mut self, index: u32, args: &'e [hir::Arg], d: R) {
        let Some(function) = self.hir.externs.get(index as usize).cloned() else { return self.broken("a function that is not there") };
        let start = self.next as R;
        for _ in args {
            self.temp();
        }
        let (mut outs, mut used) = (vec![], vec![]);
        for (i, arg) in args.iter().enumerate() {
            let reg = start + i as R;
            match arg {
                hir::Arg::Value(e) => {
                    self.go(e, Dst::Reg(reg));
                    self.hold(reg, &e.ty);
                }
                hir::Arg::Place(place) => {
                    let later: Vec<&Expr> = args[i + 1..].iter().flat_map(parts).collect();
                    let (path, more) = self.path(place, &later);
                    outs.push((i, self.reg(place.slot), path));
                    used.extend(more);
                }
            }
        }
        self.out.foreign.push(ForeignCode { function, outs });
        let call = self.out.foreign.len() as u32 - 1;
        self.emit(Op::Foreign { d, start, call });
        for (i, arg) in args.iter().enumerate() {
            if let hir::Arg::Value(e) = arg {
                self.done(Operand { reg: start + i as R, temp: true }, &e.ty);
            }
        }
        used.into_iter().for_each(|(o, e)| self.done(o, &e.ty));
    }

    /// Builtins that call a function that they were given: loops that are written out here, so nothing runs inside of another run.
    fn machine(&mut self, name: &str, args: &'e [Expr], d: R) {
        match (name, args) {
            ("fail", [msg]) => {
                let o = self.operand(msg, &[]);
                self.emit(Op::Fail(o.reg));
            }
            ("web_serve", [addr]) => {
                let o = self.operand(addr, &[]);
                self.does.host = true;
                self.emit(Op::WebServe { d, addr: o.reg });
                self.done(o, &addr.ty);
            }
            ("later", [make, meanwhile]) => {
                let (f, a) = (self.operand(make, &[meanwhile]), self.operand(meanwhile, &[]));
                self.does.host = true;
                self.does.light = false;
                let there = self.emit(Op::Later { d, f: f.reg, a: a.reg, to: 0 });
                self.apply(&Callee::Value(f), &[], false, d);
                self.land([there]);
                self.done(f, &make.ty);
                self.done(a, &meanwhile.ty);
            }
            ("html_cached", [key, seconds, make]) => {
                let (k, s) = (self.operand(key, &[seconds, make]), self.operand(seconds, &[make]));
                let f = self.callee(make);
                let t = self.temp();
                self.left.push(t);
                self.does.host = true;
                self.does.light = false;
                let there = self.emit(Op::CacheGet { d: t, key: k.reg, to: 0 });
                self.apply(&f, &[], false, t);
                self.emit(Op::CachePut { key: k.reg, seconds: s.reg, a: t });
                self.land([there]);
                self.emit(Op::Move(d, t));
                self.done(k, &key.ty);
                self.done(s, &seconds.ty);
            }
            ("html_forget", [key]) => {
                let k = self.operand(key, &[]);
                self.does.host = true;
                self.emit(Op::CacheForget { d, key: k.reg });
                self.done(k, &key.ty);
            }
            ("web_ask", args @ [_, _, _, _]) => {
                let start = self.next as R;
                for _ in args {
                    self.temp();
                }
                for (i, arg) in args.iter().enumerate() {
                    self.go(arg, Dst::Reg(start + i as R));
                    self.hold(start + i as R, &arg.ty);
                }
                // The handlers may do anything, and what a failed one changed is taken back.
                (self.does.host, self.does.unknown, self.does.tries, self.does.light) = (true, true, true, false);
                self.emit(Op::WebAsk { d, start });
                for (i, arg) in args.iter().enumerate() {
                    self.done(Operand { reg: start + i as R, temp: true }, &arg.ty);
                }
            }
            ("web_use", [value]) => {
                let at = self.hir.services.iter().position(|service| service.gives == value.ty);
                let Some(at) = at else { return self.broken("web_use without its service") };
                let a = self.operand(value, &[]);
                self.does.host = true;
                self.emit(Op::WebUse { d, a: a.reg, at: at as u32 });
                self.done(a, &value.ty);
            }
            ("web_tick", [seconds]) => {
                let a = self.operand(seconds, &[]);
                self.does.host = true;
                self.does.light = false;
                // The jobs are compiled with the program.
                self.emit(Op::WebTick { d, a: a.reg });
                self.done(a, &seconds.ty);
            }
            ("openapi", args @ [title, version]) => {
                let k = self.add_const(Value::Map(crate::openapi::describe(self.hir)));
                let regs = self.operands(&args.iter().collect::<Vec<_>>());
                self.emit(Op::OpenApi { d, title: regs[0].reg, version: regs[1].reg, k });
                self.done(regs[0], &title.ty);
                self.done(regs[1], &version.ty);
            }
            ("mistakes", [value]) => {
                let a = self.operand(value, &[]);
                // The functions of `@check` are called there.
                let hir = self.hir;
                for func in hir.rules.iter().flat_map(|rules| &rules.checks) {
                    let func = self.func(*func);
                    self.does.calls.push(func);
                }
                self.does.light = false;
                self.emit(Op::Mistakes { d, a: a.reg });
                self.done(a, &value.ty);
            }
            ("web_allow_origin", [origin]) => {
                let o = self.operand(origin, &[]);
                self.does.host = true;
                self.emit(Op::WebAllowOrigin { d, origin: o.reg });
                self.done(o, &origin.ty);
            }
            (name, args) if SharedOp::of(name).is_some_and(|what| what.args() == args.len()) => {
                let Some(what) = SharedOp::of(name) else { return };
                let start = self.next as R;
                for _ in args {
                    self.temp();
                }
                for (i, arg) in args.iter().enumerate() {
                    self.go(arg, Dst::Reg(start + i as R));
                    self.hold(start + i as R, &arg.ty);
                }
                self.does.shares = true;
                self.does.light = false;
                // The function that it calls runs inside of this run, as with `par_map`.
                self.does.unknown |= what.calls();
                self.does.maps |= what.calls();
                self.emit(Op::Shared { d, start, what });
                for (i, arg) in args.iter().enumerate() {
                    self.done(Operand { reg: start + i as R, temp: true }, &arg.ty);
                }
            }
            ("ws.recv", [ws]) => {
                let o = self.operand(ws, &[]);
                self.does.host = true;
                self.emit(Op::WsRecv { d, ws: o.reg });
                self.done(o, &ws.ty);
            }
            ("ws.send", [ws, msg]) => {
                let (ow, om) = (self.operand(ws, &[msg]), self.operand(msg, &[]));
                self.does.host = true;
                self.emit(Op::WsSend { d, ws: ow.reg, msg: om.reg });
                self.done(ow, &ws.ty);
                self.done(om, &msg.ty);
            }
            ("ws.join", [ws, room]) => {
                let (ow, or) = (self.operand(ws, &[room]), self.operand(room, &[]));
                self.does.host = true;
                self.emit(Op::WsJoin { d, ws: ow.reg, room: or.reg });
                self.done(ow, &ws.ty);
                self.done(or, &room.ty);
            }
            ("ws.leave", [ws, room]) => {
                let (ow, or) = (self.operand(ws, &[room]), self.operand(room, &[]));
                self.does.host = true;
                self.emit(Op::WsLeave { d, ws: ow.reg, room: or.reg });
                self.done(ow, &ws.ty);
                self.done(or, &room.ty);
            }
            ("ws.broadcast", [ws, room, msg]) => {
                let ow = self.operand(ws, &[room, msg]);
                let or = self.operand(room, &[msg]);
                let om = self.operand(msg, &[]);
                self.does.host = true;
                self.emit(Op::WsBroadcast { d, ws: ow.reg, room: or.reg, msg: om.reg });
                self.done(ow, &ws.ty);
                self.done(or, &room.ty);
                self.done(om, &msg.ty);
            }
            ("ws.close", [ws]) => {
                let o = self.operand(ws, &[]);
                self.does.host = true;
                self.emit(Op::WsClose { d, ws: o.reg });
                self.done(o, &ws.ty);
            }
            ("db.transaction", [db, f]) => {
                let o = self.operand(db, &[f]);
                let f = self.callee(f);
                let (tx, t) = (self.temp(), self.temp());
                self.left.extend([tx, t]);
                self.does.host = true;
                self.does.light = false;
                self.emit(Op::Begin { d: tx, a: o.reg });
                self.done(o, &db.ty);
                self.scope.trys += 1;
                self.apply(&f, &[tx], false, t);
                self.scope.trys -= 1;
                self.emit(Op::End { a: t });
                self.emit(Op::Move(d, t));
            }
            ("service_run", [name, tick]) => {
                let (on, ot) = (self.operand(name, &[tick]), self.operand(tick, &[]));
                self.does.host = true;
                self.emit(Op::ServiceRun { d, name: on.reg, tick: ot.reg });
                self.done(on, &name.ty);
                self.done(ot, &tick.ty);
            }
            ("list.map" | "list.filter" | "list.filter_map" | "list.flat_map", [list, f]) => {
                let (iter, f) = (self.over(list, true), self.callee(f));
                let (out, item, t) = (self.temp(), self.temp(), self.temp());
                self.left.extend([out, item, t]);
                self.emit(Op::NewList(out));
                let iter = self.places(iter, &f, list, item);
                let iter = self.open(iter);
                match name {
                    "list.filter" => {
                        let mut no = vec![];
                        self.ask(&f, item, true, false, &mut no);
                        // After a loop over the positions, the item that passed is fetched.
                        if iter.kind == Kind::Places {
                            self.emit(Op::Index { d: t, a: iter.state, i: item });
                        }
                        self.emit(Op::Push(out, if iter.kind == Kind::Places { t } else { item }));
                        self.land(no);
                    }
                    _ => {
                        self.apply(&f, &[item], false, t);
                        self.emit(match name {
                            "list.map" => Op::Push(out, t),
                            "list.filter_map" => Op::PushSome(out, t),
                            _ => Op::Extend(out, t),
                        });
                    }
                }
                self.close(&iter, item, None);
                self.emit(Op::Clear(t));
                self.end_items(&iter, &list.ty, item);
                self.emit(Op::Move(d, out));
            }
            ("list.par_map", [list, f]) => {
                let t = self.temp();
                // Like the other loops it goes over a range itself.
                let list = if let ExprKind::RangeToList(range) = &list.kind { range } else { list };
                self.go(list, Dst::Reg(t));
                self.hold(t, &list.ty);
                let o = self.operand(f, &[]);
                self.emit(Op::ParMap { d, list: t, f: o.reg });
                self.done(o, &f.ty);
            }
            ("list.fold", [list, init, f]) => {
                let iter = self.over(list, true);
                let acc = self.temp();
                self.go(init, Dst::Reg(acc));
                self.hold(acc, &init.ty);
                let (f, item) = (self.callee(f), self.temp());
                self.left.push(item);
                let grows = init.ty == Type::Str && matches!(f, Callee::Inline(_));
                self.grows[acc as usize] = grows;
                let iter = self.places(iter, &f, list, item);
                let iter = self.open(iter);
                self.apply(&f, &[acc, item], false, acc);
                self.close(&iter, item, None);
                self.end_items(&iter, &list.ty, item);
                self.load(d, acc, false);
                if grows {
                    self.emit(Op::Clear(acc));
                }
            }
            ("list.any" | "list.all" | "list.count", [list, f]) => {
                let (iter, f) = (self.over(list, true), self.callee(f));
                let (item, count) = (self.temp(), self.temp());
                self.left.push(item);
                let mut jumps = vec![];
                self.emit(Op::Int(count, 0));
                let iter = self.places(iter, &f, list, item);
                let iter = self.open(iter);
                self.ask(&f, item, false, name == "list.any", &mut jumps);
                if name == "list.count" {
                    self.emit(Op::AddIntK(count, count, 1));
                    self.land(std::mem::take(&mut jumps));
                }
                self.close(&iter, item, None);
                self.end_items(&iter, &list.ty, item);
                if name == "list.count" {
                    self.emit(Op::Move(d, count));
                } else {
                    self.emit(Op::Bool(d, name == "list.all"));
                    let end = self.jump();
                    self.land(jumps);
                    self.end_items(&iter, &list.ty, item);
                    self.emit(Op::Bool(d, name == "list.any"));
                    self.land([end]);
                }
            }
            ("list.find" | "list.position", [list, f]) => {
                let (iter, f) = (self.over(list, name == "list.find"), self.callee(f));
                let item = self.temp();
                self.left.push(item);
                let mut no = vec![];
                let iter = self.places(iter, &f, list, item);
                let iter = self.open(iter);
                self.ask(&f, item, true, false, &mut no);
                match (name, iter.kind) {
                    // The loop went over the positions.
                    ("list.position", Kind::Places) => {}
                    ("list.position", _) => drop(self.emit(Op::AddIntK(item, iter.state + 1, -1))),
                    (_, Kind::Places) => drop(self.emit(Op::Index { d: item, a: iter.state, i: item })),
                    _ => {}
                }
                self.emit(Op::Wrap { how: Wrap::Some, d, a: item });
                let end = self.jump();
                self.land(no);
                self.close(&iter, item, None);
                self.constant(&Value::None, d);
                self.land([end]);
                self.end_items(&iter, &list.ty, item);
            }
            ("list.sort_by" | "list.min_by" | "list.max_by" | "list.group_by" | "list.partition", [list, f]) => {
                let (iter, f) = (self.over(list, false), self.callee(f));
                let (keys, item, t) = (self.temp(), self.temp(), self.temp());
                self.left.extend([keys, item, t]);
                self.emit(Op::NewList(keys));
                let iter = self.places(iter, &f, list, item);
                let iter = self.open(iter);
                self.apply(&f, &[item], false, t);
                self.emit(Op::Push(keys, t));
                self.close(&iter, item, None);
                let how = match name {
                    "list.sort_by" => How::Sort,
                    "list.min_by" => How::Min,
                    "list.max_by" => How::Max,
                    "list.group_by" => How::Group,
                    _ => How::Partition,
                };
                self.emit(Op::Combine { how, d, list: iter.state, keys });
                self.end_items(&iter, &list.ty, item);
            }
            ("option.map" | "option.and_then" | "result.map", [value, f]) => {
                let (full, how) = if name == "result.map" { (0, Wrap::Ok) } else { (1, Wrap::Some) };
                let o = self.operand(value, &[f]);
                let f = self.callee(f);
                let (item, t) = (self.temp(), self.temp());
                let empty = self.emit(Op::JumpNot { a: o.reg, variant: full, to: 0 });
                self.emit(Op::Payload { d: item, a: o.reg, i: 0 });
                self.done(o, &value.ty);
                self.left.extend([item, t]);
                self.apply(&f, &[item], false, t);
                self.emit(if name == "option.and_then" { Op::Move(d, t) } else { Op::Wrap { how, d, a: t } });
                // The function may have left it where it was.
                if !matches!(&value.ty, Type::Option(ty) if !heap(ty)) {
                    self.emit(Op::Clear(item));
                }
                let end = self.jump();
                self.land([empty]);
                self.load(d, o.reg, !o.temp);
                self.land([end]);
            }
            _ => self.broken(&format!("the builtin {name} cannot be called like this")),
        }
    }
}

/// A Float that is written in the program, and is a number: with one that is not, the order of the two sides could show.
fn float_of(e: &Expr) -> Option<f64> {
    let x = match &e.kind {
        ExprKind::Const(Value::Float(x)) => *x,
        ExprKind::IntToFloat(a) => match a.kind {
            ExprKind::Const(Value::Int(i)) => i as f64,
            _ => return None,
        },
        _ => return None,
    };
    (!x.is_nan()).then_some(x)
}

/// `a + b + c` of texts, lists or Bytes as its parts, in order.
fn chain<'e>(e: &'e Expr, parts: &mut Vec<&'e Expr>) {
    match &e.kind {
        ExprKind::Binary(BinOp::Add, a, b) if matches!(e.ty, Type::Str | Type::Bytes | Type::List(_)) => {
            chain(a, parts);
            chain(b, parts);
        }
        _ => parts.push(e),
    }
}

/// How many values of this type can be inside of each other, without what Json data and functions hold.
fn levels(ty: &Type, known: &mut HashMap<*const (), usize>) -> usize {
    let mut most = |types: &mut dyn Iterator<Item = &Type>| 1 + types.map(|ty| levels(ty, known)).max().unwrap_or(0);
    let (at, found) = match ty {
        Type::List(a) | Type::Option(a) => return most(&mut [&**a].into_iter()),
        Type::Map(a, b) | Type::Result(a, b) => return most(&mut [&**a, &**b].into_iter()),
        Type::Tuple(items) => return most(&mut items.iter()),
        Type::Record(shape) => (Arc::as_ptr(shape).cast(), known.get(&Arc::as_ptr(shape).cast()).copied()),
        Type::Enum(of) => (Arc::as_ptr(of).cast(), known.get(&Arc::as_ptr(of).cast()).copied()),
        _ => return 0,
    };
    found.unwrap_or_else(|| {
        let found = match ty {
            Type::Record(shape) => shape.fields.iter().map(|(_, ty)| levels(ty, known)).max(),
            Type::Enum(of) => of.variants.iter().flat_map(|(_, types)| types).map(|ty| levels(ty, known)).max(),
            _ => None,
        };
        known.insert(at, 1 + found.unwrap_or(0));
        1 + found.unwrap_or(0)
    })
}

/// None when a value of this type does not have the form of Json data yet. Otherwise whether there is Json inside, so that only the
/// value knows how deep it is.
fn is_json(ty: &Type) -> Option<bool> {
    match ty {
        Type::Json => Some(true),
        Type::Int | Type::Str | Type::Bool => Some(false),
        Type::List(item) => is_json(item),
        Type::Map(k, v) if **k == Type::Str => is_json(v),
        _ => None,
    }
}

fn test_of(op: BinOp) -> Option<Test> {
    Some(match op {
        BinOp::Eq => Test::Eq,
        BinOp::Ne => Test::Ne,
        BinOp::Lt => Test::Lt,
        BinOp::Le => Test::Le,
        BinOp::Gt => Test::Gt,
        BinOp::Ge => Test::Ge,
        _ => return None,
    })
}

/// The test for `b ? a`.
fn swap(test: Test) -> Test {
    match test {
        Test::Lt => Test::Gt,
        Test::Le => Test::Ge,
        Test::Gt => Test::Lt,
        Test::Ge => Test::Le,
        Test::NotLt => Test::NotGt,
        Test::NotLe => Test::NotGe,
        Test::NotGt => Test::NotLt,
        Test::NotGe => Test::NotLe,
        same => same,
    }
}

/// Whole numbers have no NaN, so `!(a < b)` is `a >= b`.
fn whole(test: Test) -> Test {
    match test {
        Test::NotLt => Test::Ge,
        Test::NotLe => Test::Gt,
        Test::NotGt => Test::Le,
        Test::NotGe => Test::Lt,
        same => same,
    }
}

fn jump_k(test: Test, a: R, k: i32) -> Op {
    let to = 0;
    match whole(test) {
        Test::Lt => Op::JumpLtK { a, k, to },
        Test::Le => Op::JumpLeK { a, k, to },
        Test::Gt => Op::JumpGtK { a, k, to },
        Test::Ge => Op::JumpGeK { a, k, to },
        Test::Eq => Op::JumpEqK { a, k, to },
        _ => Op::JumpNeK { a, k, to },
    }
}

fn jump(test: Test, ty: &Type, a: R, b: R, free: u8) -> Op {
    let to = 0;
    match ty {
        Type::Int => match whole(test) {
            Test::Lt => Op::JumpLt { a, b, to },
            Test::Le => Op::JumpLe { a, b, to },
            Test::Gt => Op::JumpLt { a: b, b: a, to },
            Test::Ge => Op::JumpLe { a: b, b: a, to },
            Test::Eq => Op::JumpEq { a, b, to },
            _ => Op::JumpNe { a, b, to },
        },
        Type::Float => Op::JumpFloat { test, a, b, to },
        _ => Op::JumpCmp { test, free, a, b, to },
    }
}
