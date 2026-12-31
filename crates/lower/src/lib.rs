//! From the tree of the checker to the IR of native code, one function after the other, as far as they are reached. docs/ir.md is the
//! contract, and `crates/vm` says what a program means: the order in which things run, the places of errors, and what counts as a step.
//!
//! | File | Has |
//! |---|---|
//! | `ssa.rs` | One function while it is made: blocks, values, variables |
//! | `own.rs` | Who has a reference: what is alive, and how it is given back at the end of a block and on the way of an error |
//! | `shape.rs` | A value as its components: fields, variants, boxes, constants |
//! | `info.rs` | The last read of each variable, where its value is handed over |
//! | `expr.rs` | Expressions, conditions, calls, errors, `try` |
//! | `numbers.rs` | Whole numbers, and comparisons |
//! | `place.rs` | What changes: variables, and places inside of them |
//! | `pattern.rs` | `match`, and names that a pattern gives |
//! | `loops.rs` | Loops, and builtins that are given a function |
//! | `builtin.rs` | All other builtins |
//!
//! A value of the program is a list of values of the IR, one for each component. `go` gives one that whoever asked for it now has: each `ptr`
//! in it is a reference that has to be given on or back. `look` gives one to read only, for as long as nothing changes. Both give `None` when
//! the code never gets there, as after `return`, and then nothing more may be written until another block begins.
//!
//! What is nested in the program is nested here too, so this needs a large stack, like the parser and the checker.
mod able;
mod builtin;
mod expr;
mod info;
mod loops;
mod maps;
mod numbers;
mod own;
mod pattern;
mod place;
mod shape;
mod ssa;
mod text;

pub use able::can_run;
use info::Info;
use own::{Held, Level};
use ssa::{Build, Var, NOWHERE};
use std::collections::HashMap;
use std::mem::take;
use tanda_core::hir::{self, Expr, Lambda};
use tanda_core::{Error, Span, Type};
use tanda_ir::{abi, Block, End, Kind, Module, Op, Site, Static, Val, CAPTURED};
use tanda_layout::Tables;

/// More slots than this in one function are refused, as by the interpreter.
const MAX_SLOTS: u32 = 65_000;
/// More values and blocks than this in one function are refused.
const MAX_SIZE: usize = 20_000_000;

#[derive(Debug, Clone)]
pub struct Lowered {
    pub module: Module,
    pub tables: Tables,
}

/// The module for this function and all that it needs. `main` is `program.main`, or one of the tests. It becomes the first function.
pub fn lower(program: &hir::Program, main: &hir::Func) -> Result<Lowered, Error> {
    let mut lowered = lower_plain(program, main)?;
    tanda_ir::fewer_checks(&mut lowered.module);
    Ok(lowered)
}

/// The same as it is written down first, before any pass has looked at it
pub fn lower_plain(program: &hir::Program, main: &hir::Func) -> Result<Lowered, Error> {
    lower_plain_as(program, main, Whole::Checked)
}

/// What `+`, `-` and `*` of whole numbers that are written in the program do when the result does not fit. Nothing else is meant: what
/// divides, the builtins and the end of a range are the same in both.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Whole {
    /// The run ends with an error, as SPEC.md says
    #[default]
    Checked,
    /// Only the low 64 bits stay. For `--wrap-overflow`, which somebody has to ask for.
    Wrapping,
}

/// `lower_plain` with this kind of whole numbers
pub fn lower_plain_as(program: &hir::Program, main: &hir::Func, whole: Whole) -> Result<Lowered, Error> {
    let mut l = Lower {
        hir: program,
        module: Module::default(),
        tables: Tables::default(),
        funcs: vec![None; program.funcs.len()],
        wrappers: vec![None; program.funcs.len()],
        jobs: vec![],
        sites: HashMap::new(),
        texts: HashMap::new(),
        b: Build::new(),
        scope: Scope::default(),
        held: vec![],
        levels: vec![],
        span: Span::default(),
        func: 0,
        results: vec![],
        lambdas: 0,
        error: None,
        whole,
    };
    l.reach(Job::Func(main));
    l.module.exports.push(0);
    while let Some((id, job)) = l.jobs.pop() {
        l.job(id, job);
        if let Some(error) = l.error.take() {
            return Err(error);
        }
    }
    l.module.layouts = l.tables.types.layouts.clone();
    l.module.blocks = l.tables.types.blocks.clone();
    Ok(Lowered { module: l.module, tables: l.tables })
}

enum Job<'e> {
    Func(&'e hir::Func),
    /// The lambda, its type, the types of what it captured, and its name in the module
    Lambda(&'e Lambda, &'e Type, Vec<u32>, String),
    /// A function of the program that is used as a value
    Wrapper(u32),
}

/// One variable of the program
#[derive(Clone, Copy)]
struct Slot {
    /// Its type, a position in `Types::list`
    ty: u32,
    /// The first of its components, which follow each other
    first: Var,
}

/// Where `return` goes, and what it leaves alive: everything below `base`
#[derive(Default)]
struct Exit<'e> {
    block: Option<Block>,
    base: usize,
    /// The type of the result
    ty: Option<&'e Type>,
}

/// A loop of the program around what is being written
struct Around {
    base: usize,
    again: Block,
    out: Block,
}

/// The function that is being written, or a lambda inside of it that becomes part of it
#[derive(Default)]
struct Scope<'e> {
    slots: Vec<Option<Slot>>,
    info: Info,
    exit: Exit<'e>,
    loops: Vec<Around>,
}

struct Lower<'e> {
    whole: Whole,
    hir: &'e hir::Program,
    module: Module,
    tables: Tables,
    funcs: Vec<Option<u32>>,
    wrappers: Vec<Option<u32>>,
    jobs: Vec<(u32, Job<'e>)>,
    sites: HashMap<(u32, u32, u32), i64>,
    texts: HashMap<Vec<u8>, u32>,
    b: Build,
    scope: Scope<'e>,
    /// What has to be given back, from the outside to the inside
    held: Vec<Held>,
    /// The function, and each `try` inside of it that is open
    levels: Vec<Level>,
    span: Span,
    /// The one that is being written, a position in `Module::funcs`
    func: u32,
    /// Its results after the status
    results: Vec<Kind>,
    lambdas: usize,
    error: Option<Error>,
}

impl<'e> Lower<'e> {
    // Functions

    fn reach(&mut self, job: Job<'e>) -> u32 {
        let id = self.module.funcs.len() as u32;
        self.module.funcs.push(tanda_ir::Func::default());
        self.jobs.push((id, job));
        id
    }

    /// The function of the module for this one of the program
    fn func(&mut self, index: u32) -> u32 {
        if let Some(id) = self.funcs[index as usize] {
            return id;
        }
        let id = self.reach(Job::Func(&self.hir.funcs[index as usize]));
        self.funcs[index as usize] = Some(id);
        id
    }

    fn wrapper(&mut self, index: u32) -> u32 {
        if let Some(id) = self.wrappers[index as usize] {
            return id;
        }
        let id = self.reach(Job::Wrapper(index));
        self.wrappers[index as usize] = Some(id);
        id
    }

    fn job(&mut self, id: u32, job: Job<'e>) {
        self.b = Build::new();
        self.held.clear();
        self.levels = vec![Level::new(0)];
        self.func = id;
        let (name, params) = match job {
            Job::Func(f) => self.function(f),
            Job::Lambda(lambda, ty, captured, name) => self.lambda(lambda, ty, &captured, name),
            Job::Wrapper(index) => self.pass_on(index),
        };
        let results = [vec![Kind::Int], take(&mut self.results)].concat();
        self.module.funcs[id as usize] = std::mem::replace(&mut self.b, Build::new()).finish(name, params, results);
    }

    fn function(&mut self, f: &'e hir::Func) -> (String, Vec<Kind>) {
        self.span = f.span;
        self.results = self.kinds(&f.result);
        if f.slots > MAX_SLOTS {
            self.too_big();
        }
        self.scope = Scope { slots: vec![None; f.slots as usize], info: Info::of_func(f), ..Scope::default() };
        let mut params = vec![];
        for (slot, ty) in (0..).zip(&f.types) {
            let vals = self.params(ty, &mut params);
            self.bind(slot, ty, vals, true);
        }
        self.body(f);
        (f.name.clone(), params)
    }

    /// Everything after the parameters. None when nothing gets to the end.
    fn body(&mut self, f: &'e hir::Func) -> Option<()> {
        self.conditions(&f.requires, "R006", "requires", &f.name)?;
        self.scope.exit = Exit { block: None, base: self.held.len(), ty: Some(&f.result) };
        let value = self.go_as(&f.body, &f.result);
        let mut value = self.exits(value)?;
        if !f.ensures.is_empty() {
            let base = self.held.len();
            self.bind(f.result_slot, &f.result, value, true);
            self.conditions(&f.ensures, "R007", "ensures", &f.name)?;
            self.held.truncate(base);
            value = self.values(f.result_slot);
        }
        self.give_back(0);
        self.ret(value);
        Some(())
    }

    /// The code of a function value: its block, which it does not own, and then the arguments.
    fn lambda(&mut self, lambda: &'e Lambda, ty: &'e Type, captured: &[u32], name: String) -> (String, Vec<Kind>) {
        let Type::Fn(types, result) = ty else { unreachable!("a lambda without its type") };
        self.span = lambda.body.span;
        self.results = self.kinds(result);
        self.scope = Scope { slots: vec![None; lambda.slots as usize], info: Info::of_lambda(lambda), ..Scope::default() };
        let mut params = vec![Kind::Ptr];
        let block = self.b.param(0, Kind::Ptr);
        for (slot, ty) in (0..).zip(types) {
            let vals = self.params(ty, &mut params);
            self.bind(slot, ty, vals, true);
        }
        // Who calls holds the block meanwhile, so what is in it stays there.
        let layout = self.tables.types.func_block(captured);
        let layout = self.block_layout(layout);
        let mut at = 0;
        for (slot, id) in (lambda.params..).zip(captured) {
            let ty = self.tables.types.list[*id as usize].ty.clone();
            let n = self.tables.types.parts(*id).len();
            let vals = (at..at + n).map(|i| self.load_part(layout, i, block, CAPTURED)).collect();
            at += n;
            self.bind(slot, &ty, vals, false);
        }
        self.scope.exit = Exit { block: None, base: 0, ty: Some(result) };
        let value = self.go_as(&lambda.body, result);
        if let Some(value) = self.exits(value) {
            self.give_back(0);
            self.ret(value);
        }
        (name, params)
    }

    fn pass_on(&mut self, index: u32) -> (String, Vec<Kind>) {
        let f = &self.hir.funcs[index as usize];
        let mut params = vec![Kind::Ptr];
        self.b.param(0, Kind::Ptr);
        let mut args = vec![];
        for ty in &f.types {
            args.extend(self.params(ty, &mut params));
        }
        self.results = self.kinds(&f.result);
        let kinds = [vec![Kind::Int], self.results.clone()].concat();
        let func = self.func(index);
        let out = self.b.many(Op::Call(func, args), &kinds);
        self.b.end(End::Ret(out));
        (format!("{} as a value", f.name), params)
    }

    /// Parameters of the function for one value
    fn params(&mut self, ty: &Type, all: &mut Vec<Kind>) -> Vec<Val> {
        let kinds = self.kinds(ty);
        all.extend(&kinds);
        kinds.iter().map(|k| self.b.param(0, *k)).collect()
    }

    /// The end of a function: the value of its body, or what a `return` gave. None when nothing gets there.
    fn exits(&mut self, value: Option<Vec<Val>>) -> Option<Vec<Val>> {
        let exit = take(&mut self.scope.exit);
        let Some(block) = exit.block else { return value };
        if let Some(value) = value {
            self.give_back(exit.base);
            self.b.jump(block, value);
        }
        self.held.truncate(exit.base);
        self.b.seal(block);
        self.b.go_to(block);
        Some(self.b.params(block))
    }

    fn ret(&mut self, value: Vec<Val>) {
        let mut out = vec![self.b.int(0)];
        out.extend(value);
        self.b.end(End::Ret(out));
    }

    fn conditions(&mut self, conditions: &'e [Expr], code: &'static str, word: &str, name: &str) -> Option<()> {
        for (i, e) in conditions.iter().enumerate() {
            let which = if conditions.len() > 1 { format!("{word} {}", i + 1) } else { word.to_string() };
            self.check(e, None, code, format!("{which} of {name} does not hold").into())?;
        }
        Some(())
    }

    // The module

    fn site(&mut self) -> Val {
        let at = self.site_of(self.span);
        self.b.int(at)
    }

    fn site_of(&mut self, span: Span) -> i64 {
        let (sites, func) = (&mut self.module.sites, self.func);
        *self.sites.entry((span.start, span.end, func)).or_insert_with(|| {
            sites.push(Site { start: span.start, end: span.end, func });
            sites.len() as i64 - 1
        })
    }

    fn text(&mut self, text: &str) -> Val {
        let id = self.tables.types.id(&Type::Str);
        let block = self.block_of(id);
        let statics = &mut self.module.statics;
        let at = *self.texts.entry(text.as_bytes().to_vec()).or_insert_with(|| {
            statics.push(Static::Text(block, text.as_bytes().to_vec()));
            statics.len() as u32 - 1
        });
        self.b.one(Op::Static(at), Kind::Ptr)
    }

    /// Calls a function of the runtime. `more` are the kinds of the results that follow the fixed ones.
    fn rt(&mut self, name: &str, args: Vec<Val>, more: &[Kind]) -> Vec<Val> {
        let Some(at) = abi::find(name) else { unreachable!("{name} is not in the table") };
        let kinds = [abi::TABLE[at as usize].results, more].concat();
        self.b.many(Op::Rt(at, args), &kinds)
    }

    // Mistakes

    fn too_big(&mut self) {
        self.error = Some(Error { span: Some(self.span), ..Error::new("R009", "this function is too big, divide it") });
    }

    /// The checker does not let this through. Nothing follows, and the program is refused.
    fn broken<T>(&mut self, what: &str) -> Option<T> {
        let error = Error::new("R009", format!("a mistake of tanda itself: {what}"));
        self.error.get_or_insert(Error { span: Some(self.span), ..error });
        if self.b.here() != NOWHERE {
            self.b.end(End::Trap);
        }
        None
    }

    /// The name of the next lambda in the module
    fn lambda_name(&mut self) -> String {
        self.lambdas += 1;
        format!("lambda {}", self.lambdas)
    }
}
