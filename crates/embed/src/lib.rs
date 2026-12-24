//! Tanda inside of a program in Rust: load a program once, take a function by its name, and call it many times with values.
//! `docs/embedding.md` says how to use it and what it guarantees.
//!
//! `values.rs` checks what comes in from outside. The machine relies on the types of the checker, so nothing gets past this crate that does
//! not fit them.
mod values;

use std::collections::HashMap;
use std::mem::take;
use std::sync::Arc;
use tanda_core::closest;
use tanda_core::types::RECORDS;
use tanda_core::value::{EnumValue, Record};
use tanda_vm::{Compiled, Machine};
use values::{check, Checked, Names, Struct};

pub use tanda_core::{CType, Change, Diag, Error, Extern, Files, Found, Host, Lost, Need, Sources, Span, Type, Value};
pub use tanda_vm::Limits;

/// The stack that a thread has to have left when it calls something here, in bytes. The deepest data that the limits allow needs a part of
/// it, and an ordinary call very little. A thread with less can crash, which no error can catch. Code without optimizations (`opt-level = 0`
/// for this crate) needs more. A profile that optimizes this crate and not the other crates of Tanda needs 4 MB, and gets 1 MB here.
/// `Program::load` brings its own stack, and what a host does with it comes on top.
pub const STACK: usize = if cfg!(not_optimized) { 4 << 20 } else { 1 << 20 };

/// For the parser and the checker, which call themselves for what is nested. The system only gives what is used.
const LOAD_STACK: usize = 256 << 20;

/// A program that was checked and compiled. A copy is cheap, and all copies are the same program.
#[derive(Clone)]
pub struct Program(Arc<Loaded>);

struct Loaded {
    code: Compiled,
    funcs: Vec<Known>,
    /// The names of functions with type parameters, of which there are only the copies that the program uses
    open: Vec<String>,
    needs: Vec<Need>,
    names: Names,
}

/// What callers may know about a function
struct Known {
    name: String,
    params: Vec<Type>,
    result: Type,
    /// Why it cannot be called from outside
    closed: bool,
    /// It gives parameters back, so it needs places to call it.
    changes: bool,
}

impl Program {
    /// Parses, checks and compiles. Nothing runs, also not the statements outside of functions. `Diag::render` makes a message of one
    /// line, and `diag.span.place(source)` gives line and column.
    ///
    /// This starts a thread, and no call does.
    pub fn load(source: &str) -> Result<Program, Vec<Diag>> {
        Program::load_with(&mut Sources::new(source), &mut tanda_core::NoFiles)
    }

    /// The same for a program that uses other files. `files` gives them: a function from a path, such as `lib/vec.tanda`, to its text is
    /// enough. It is asked for no other files than those after `use`, and nothing here looks at a disk.
    ///
    /// Afterwards `sources` has all of the texts, and knows to which file a place belongs, for the errors of `load_with` and those of a call:
    /// `sources.render(&diag)`, `sources.other(span)` and `sources.place(span)`.
    pub fn load_with(sources: &mut Sources, files: &mut (dyn Files + Send)) -> Result<Program, Vec<Diag>> {
        std::thread::scope(|scope| {
            let thread = std::thread::Builder::new().stack_size(LOAD_STACK).spawn_scoped(scope, || load(sources, files));
            match thread {
                Ok(thread) => thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
                Err(e) => Err(vec![Diag::new("R009", Span::default(), format!("the system gives no thread to load in: {e}"))]),
            }
        })
    }

    /// The function with this name, when it has this signature, written as in `fn([Float], State) -> [Float]`. An error says what the
    /// signature is. The names of structs and enums are compared here, and what is in them when a value comes.
    pub fn function(&self, name: &str, signature: &str) -> Result<Function, Error> {
        if self.0.open.iter().any(|open| open == name) {
            let msg = format!("{name} has type parameters: write a function in the program that calls it with the types you need");
            return Err(Error::new("C023", msg));
        }
        let Some(index) = self.0.funcs.iter().position(|f| f.name == name) else {
            let near = closest(name, self.0.funcs.iter().map(|f| f.name.as_str()));
            let near = near.map(|n| format!(", did you mean \"{n}\"?")).unwrap_or_default();
            return Err(Error::new("C010", format!("there is no function \"{name}\"{near}")));
        };
        let known = &self.0.funcs[index];
        let is = Type::Fn(known.params.clone(), Box::new(known.result.clone())).to_string();
        let plain = |text: &str| text.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        let same = plain(&is) == plain(signature) || (known.result == Type::Unit && plain(&is) == plain(signature) + "->()");
        if !same {
            return Err(Error::new("C023", format!("{name} is {is}, and not {signature}")));
        }
        if known.closed {
            return Err(Error::new("C023", format!("{name} is {is}, and a function cannot go into a program or out of it")));
        }
        if known.changes {
            let msg = format!("{name} changes a place of its caller, which only the program has: call one that gives back the new value");
            return Err(Error::new("C023", msg));
        }
        Ok(Function { program: self.0.clone(), index })
    }

    /// What the program declares with `needs`, for `Host::declare`.
    pub fn needs(&self) -> &[Need] {
        &self.0.needs
    }

    /// A struct of the program, with its fields in any order. Only structs that some function takes or gives back are known.
    pub fn record<'a>(&self, name: &str, fields: impl IntoIterator<Item = (&'a str, Value)>) -> Result<Value, Error> {
        let Some(Struct { shape, names }) = self.0.names.records.get(name) else {
            return Err(Error::new("C010", format!("no function takes or gives back a struct \"{name}\"")));
        };
        let mut values: Vec<Option<Value>> = vec![None; names.len()];
        for (field, value) in fields {
            let place = shape.index(field).ok_or_else(|| Error::new("C020", format!("{name} has no field \"{field}\"")))?;
            if values[place].replace(value).is_some() {
                return Err(Error::new("C011", format!("the field \"{field}\" of {name} is there twice")));
            }
        }
        let missing = values.iter().position(Option::is_none).map(|i| &names[i]);
        if let Some(field) = missing {
            return Err(Error::new("C020", format!("the field \"{field}\" of {name} is missing")));
        }
        let record = Record { name: shape.name.clone(), names: names.clone(), fields: values.into_iter().flatten().collect() };
        let value = Value::Record(Arc::new(record));
        check(&value, &Type::Record(shape.clone()), &self.0.names, &Limits::default()).map_err(|wrong| wrong.error(name))?;
        Ok(value)
    }

    /// `Level::High(3)` is `variant("Level", "High", [Value::Int(3)])`. Only enums that some function takes or gives back are known.
    pub fn variant(&self, name: &str, variant: &str, args: impl IntoIterator<Item = Value>) -> Result<Value, Error> {
        let Some(of) = self.0.names.enums.get(name) else {
            return Err(Error::new("C010", format!("no function takes or gives back an enum \"{name}\"")));
        };
        let place = of.variants.iter().position(|(n, _)| **n == *variant);
        let place = place.ok_or_else(|| Error::new("C020", format!("{name} has no {variant}")))?;
        let value = Value::Enum(Arc::new(EnumValue { of: of.clone(), variant: place as u32, args: args.into_iter().collect() }));
        check(&value, &Type::Enum(of.clone()), &self.0.names, &Limits::default()).map_err(|wrong| wrong.error(name))?;
        Ok(value)
    }
}

fn load(sources: &mut Sources, files: &mut dyn Files) -> Result<Program, Vec<Diag>> {
    let tree = tanda_syntax::load(sources, files)?;
    let program = tanda_check::check_all(&tree, sources)?;
    let code = Compiled::new(&program).map_err(|e| vec![Diag::new(e.code, e.span.unwrap_or_default(), e.msg)])?;
    let structs = tree.structs.iter().map(|s| s.name.text.clone()).chain(RECORDS.iter().map(|(name, _)| name.to_string()));
    let mut names = Names { structs: structs.collect(), records: HashMap::new(), enums: HashMap::new() };
    let mut open = vec![];
    for f in tree.funcs.iter().filter(|f| f.letters.iter().any(|l| l.is.is_none())) {
        open.push(f.of.as_ref().map_or(String::new(), |of| format!("{}::", of.text)) + &f.name.text);
    }
    let mut funcs = vec![];
    for f in program.funcs {
        let mut closed = false;
        let mut seen = HashMap::new();
        for ty in f.types.iter().chain([&f.result]) {
            closed |= names.learn(ty, &mut seen);
        }
        funcs.push(Known { name: f.name, params: f.types, result: f.result, closed, changes: !f.changes.is_empty() });
    }
    Ok(Program(Arc::new(Loaded { code, funcs, open, needs: program.needs, names })))
}

/// A function of a loaded program, to be called with a `Caller` of the same program.
#[derive(Clone)]
pub struct Function {
    program: Arc<Loaded>,
    index: usize,
}

impl Function {
    pub fn name(&self) -> &str {
        &self.known().name
    }
    pub fn params(&self) -> &[Type] {
        &self.known().params
    }
    pub fn result(&self) -> &Type {
        &self.known().result
    }
    fn known(&self) -> &Known {
        &self.program.funcs[self.index]
    }
}

/// Calls functions of one program, one after the other, on the thread that asks for it. It keeps the memory that a call needs for the
/// next one. Each thread that calls at the same time has its own.
pub struct Caller {
    program: Arc<Loaded>,
    machine: Machine,
    args: Vec<Value>,
    steps: u64,
    /// For each call. They may be changed between two calls.
    pub limits: Limits,
}

impl Caller {
    pub fn new(program: &Program, limits: Limits) -> Caller {
        Caller { program: program.0.clone(), machine: Machine::default(), args: vec![], steps: 0, limits }
    }

    /// Calls the function. When an argument does not fit its type, that is error R004 and nothing runs. After any error the changes that
    /// `host` still keeps to itself are taken back, nothing of the call remains, and the next call works.
    pub fn call(&mut self, function: &Function, args: impl IntoIterator<Item = Value>, host: &dyn Host) -> Result<Value, Error> {
        self.steps = 0;
        let known = function.known();
        if !Arc::ptr_eq(&function.program, &self.program) {
            return Err(Error::new("R004", format!("{} belongs to another program than this caller", known.name)));
        }
        // Out of `self` meanwhile, so that nothing is left behind when the host panics.
        let mut all = take(&mut self.args);
        // One more than fits is enough to know.
        all.extend(args.into_iter().take(known.params.len() + 1));
        if all.len() != known.params.len() {
            let (most, n) = (known.params.len(), all.len());
            all.clear();
            self.args = all;
            let found = if n > most { "more".to_string() } else { n.to_string() };
            return Err(Error::new("R004", format!("{} takes {most} arguments, found {found}", known.name)));
        }
        for (i, (arg, ty)) in all.iter().zip(&known.params).enumerate() {
            if let Err(wrong) = check(arg, ty, &self.program.names, &self.limits) {
                all.clear();
                self.args = all;
                return Err(wrong.error(&format!("argument {} of {}", i + 1, known.name)));
            }
        }
        let save = host.savepoint();
        let checked = Checked { host, names: &self.program.names, limits: &self.limits };
        let result = self.machine.call(&self.program.code, function.index, all.drain(..), &checked, &self.limits);
        all.clear();
        self.args = all;
        self.steps = self.machine.steps();
        clean(result, host, save)
    }

    /// Runs the statements outside of functions, or `fn main()` when there are none, and gives their value.
    pub fn run(&mut self, host: &dyn Host) -> Result<Value, Error> {
        let save = host.savepoint();
        let result =
            self.machine.run(&self.program.code, &Checked { host, names: &self.program.names, limits: &self.limits }, &self.limits);
        self.steps = self.machine.steps();
        clean(result, host, save)
    }

    /// The steps that the last call took, also when it ended with an error. The same number on every computer.
    pub fn steps(&self) -> u64 {
        self.steps
    }
}

fn clean(result: Result<Value, Error>, host: &dyn Host, save: usize) -> Result<Value, Error> {
    result.map_err(|mut error| {
        if let Err(second) = host.rollback(save) {
            error.msg.push_str(&format!("; {}", second.msg));
        }
        error
    })
}

/// The field of a struct or record that came out of a program.
pub fn field<'v>(value: &'v Value, name: &str) -> Option<&'v Value> {
    let Value::Record(record) = value else { return None };
    record.fields.get(record.names.iter().position(|n| **n == *name)?)
}

/// A host that has nothing: every use of files, programs, the network and variables is error R011. What the program prints is dropped.
pub struct Nothing;

/// The same as `Nothing`, and each line that the program prints goes to this function.
pub struct Prints<F: Fn(&str) + Send + Sync>(pub F);

impl Host for Nothing {
    fn call(&self, name: &str, _: &[Value], _: &[Type]) -> Result<Value, Error> {
        Err(Error::new("R011", format!("{name} is not allowed here")))
    }
    fn declare(&self, _: &[Need]) -> Result<(), Error> {
        Ok(())
    }
    fn savepoint(&self) -> usize {
        0
    }
    fn rollback(&self, _: usize) -> Result<(), Error> {
        Ok(())
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        Ok(vec![])
    }
    fn print(&self, _: &str) {}
}

impl<F: Fn(&str) + Send + Sync> Host for Prints<F> {
    fn call(&self, name: &str, args: &[Value], types: &[Type]) -> Result<Value, Error> {
        Nothing.call(name, args, types)
    }
    fn declare(&self, needs: &[Need]) -> Result<(), Error> {
        Nothing.declare(needs)
    }
    fn savepoint(&self) -> usize {
        Nothing.savepoint()
    }
    fn rollback(&self, savepoint: usize) -> Result<(), Error> {
        Nothing.rollback(savepoint)
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        Nothing.commit()
    }
    fn print(&self, line: &str) {
        (self.0)(line)
    }
}

/// The example in the documentation is compiled and run as a test.
#[cfg(doctest)]
#[doc = include_str!("../../../docs/embedding.md")]
struct Documentation;
