//! Each function of the table, called as compiled code does it: through the address in the context, with a context that the test made.
//! Every `Kit` looks for blocks that are left, freed twice or changed after they were freed.
mod calls;
mod convert;
mod enter;
mod limits;
mod lists;
mod maps;
mod memory;
mod texts;

use crate::heap::{self, count, len};
use crate::run::Run;
use crate::{Checks, Context, Limits};
use std::sync::Mutex;
use tanda_core::builtins;
use tanda_core::host::Change;
use tanda_core::types::parse;
use tanda_core::{Error, Host, Need, Type, Value};
use tanda_ir::abi::{find, Function, Pair, AREA, FUNCTIONS, TABLE};
use tanda_ir::{Module, Site};
use tanda_layout::{Call, Check, Tables, What};

/// Remembers what it was asked for.
#[derive(Default)]
struct Outside {
    said: Mutex<Vec<String>>,
}

impl Host for Outside {
    fn call(&self, name: &str, args: &[Value], _: &[Type]) -> Result<Value, Error> {
        self.said.lock().unwrap().push(format!("{name}{args:?}"));
        match (name, args) {
            ("read", [Value::Str(path)]) if &**path == "missing" => Err(Error::new("R010", "missing is not there")),
            ("read", [path]) => Ok(path.clone()),
            _ => Ok(Value::Unit),
        }
    }
    fn declare(&self, _: &[Need]) -> Result<(), Error> {
        Ok(())
    }
    fn savepoint(&self) -> usize {
        7
    }
    fn rollback(&self, savepoint: usize) -> Result<(), Error> {
        self.said.lock().unwrap().push(format!("back to {savepoint}"));
        Ok(())
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        Ok(vec![])
    }
    fn print(&self, line: &str) {
        self.said.lock().unwrap().push(line.to_string());
    }
}

/// What `lower` would say about a program. Types are written as in a signature.
struct Plan {
    tables: Tables,
}

impl Plan {
    fn new() -> Plan {
        let mut plan = Plan { tables: Tables::default() };
        for ty in ["()", "Int", "Str", "Bytes", "Json", "[Int]", "[Str]"] {
            plan.ty(ty);
        }
        plan
    }
    fn ty(&mut self, ty: &str) -> u32 {
        self.tables.types.id(&parse(ty))
    }
    fn call(&mut self, what: What, place: Option<&str>, args: &[&str], result: &str) -> u64 {
        let args = args.iter().map(|ty| self.ty(ty)).collect();
        let place = place.map(|ty| self.ty(ty));
        let result = self.ty(result);
        self.tables.calls.push(Call { what, args, place, result });
        self.tables.calls.len() as u64 - 1
    }
    fn builtin(&mut self, name: &str, args: &[&str], result: &str) -> u64 {
        let what = What::Builtin(builtins::find(name).unwrap().0, vec![]);
        self.call(what, None, args, result)
    }
    fn check(&mut self, code: &'static str, text: &str, sides: Option<&str>, message: bool) -> u64 {
        let sides = sides.map(|ty| self.ty(ty));
        self.tables.checks.push(Check { code, text: text.into(), sides, message });
        self.tables.checks.len() as u64 - 1
    }
    fn module(&self) -> Module {
        Module {
            layouts: self.tables.types.layouts.clone(),
            blocks: self.tables.types.blocks.clone(),
            sites: vec![Site::default(), Site { start: 3, end: 5, func: 0 }],
            ..Module::default()
        }
    }
    fn test(self, limits: Limits, run: impl Fn(&mut Kit)) {
        self.test_with(limits, Checks { keep: true, fail_at: None }, run)
    }
    fn test_with(self, limits: Limits, checks: Checks, run: impl Fn(&mut Kit)) {
        let (module, host) = (self.module(), Outside::default());
        let mut kit = Kit { run: Run::new(&module, &self.tables, &host, &limits, &checks), tables: &self.tables, host: &host };
        run(&mut kit);
        kit.done();
    }
}

struct Kit<'a> {
    run: Run<'a>,
    tables: &'a Tables,
    host: &'a Outside,
}

impl Kit<'_> {
    fn context(&mut self) -> &mut Context {
        unsafe { &mut *self.run.context().cast::<Context>() }
    }
    fn area(&mut self) -> &mut [u64] {
        unsafe { std::slice::from_raw_parts_mut(self.run.context().add(AREA as usize).cast(), 64) }
    }
    /// Calls the function with this name, with `more` in the area.
    fn rt(&mut self, name: &str, args: &[u64], more: &[u64]) -> Pair {
        self.area()[..more.len()].copy_from_slice(more);
        let i = find(name).unwrap() as usize;
        assert_eq!(args.len(), TABLE[i].args.len(), "{name}");
        let arg = |i: usize| args.get(i).copied().unwrap_or(0xbad);
        let context = self.run.context();
        unsafe {
            let functions = context.add(FUNCTIONS as usize).cast::<*const Function>().read();
            (*functions.add(i))(context, arg(0), arg(1), arg(2), arg(3), arg(4))
        }
    }
    fn ty(&self, ty: &str) -> u32 {
        self.tables.types.find(&parse(ty)).unwrap()
    }
    /// The components of a value of this type
    fn give(&mut self, ty: &str, value: Value) -> Vec<u64> {
        let ty = self.ty(ty);
        self.rt_ref().words_of(ty, &value).unwrap()
    }
    fn one(&mut self, ty: &str, value: Value) -> u64 {
        self.give(ty, value)[0]
    }
    fn text(&mut self, text: &str) -> u64 {
        self.one("Str", Value::str(text))
    }
    fn rt_ref(&mut self) -> &crate::run::Runtime<'_> {
        self.run.runtime()
    }
    /// The value of these components, which are gone after this
    fn take(&mut self, ty: &str, words: &[u64]) -> Value {
        let ty = self.ty(ty);
        let run = self.rt_ref();
        unsafe {
            let value = run.to_value(ty, words);
            run.release_words(run.parts(ty), words);
            value
        }
    }
    fn free(&mut self, block: u64) {
        unsafe { self.rt_ref().heap.release(block as *mut u8) }
    }
    fn keep(&mut self, block: u64) {
        unsafe { heap::retain(block as *mut u8) }
    }
    fn error(&mut self) -> String {
        let error = self.run.rt().take_error().expect("an error");
        format!("{} {}", error, error.span.map_or(String::new(), |s| format!("@{}", s.start)))
    }
    /// Calls it and expects this error at the second site.
    fn fails(&mut self, name: &str, args: &[u64], more: &[u64], error: &str) {
        assert_eq!(self.rt(name, args, more), Pair { a: 1, b: 0 }, "{name}");
        assert_eq!(self.error(), format!("{error} @3"), "{name}");
    }
    /// All steps that were taken so far
    fn steps(&mut self) -> u64 {
        self.run.rt().used()
    }
    fn said(&self) -> Vec<String> {
        std::mem::take(&mut *self.host.said.lock().unwrap())
    }
    fn done(self) {
        let unit = self.tables.types.find(&Type::Unit).unwrap();
        self.run.end(0, unit).0.expect("nothing is left");
    }
}

fn ints(items: &[i64]) -> Value {
    Value::list(items.iter().map(|x| Value::Int(*x)).collect())
}
fn strs(items: &[&str]) -> Value {
    Value::list(items.iter().map(Value::str).collect())
}
/// Shows a value with everything that `==` does not see, such as `-0.0`.
fn seen(value: &Value) -> String {
    format!("{value:?}")
}
fn count_of(block: u64) -> i64 {
    unsafe { count(block as *const u8) }
}
fn len_of(block: u64) -> usize {
    unsafe { len(block as *const u8) }
}

#[test]
fn names_and_order() {
    let ours: Vec<_> = crate::table::names().collect();
    assert_eq!(ours, TABLE.iter().map(|r| r.name).collect::<Vec<_>>());
}
