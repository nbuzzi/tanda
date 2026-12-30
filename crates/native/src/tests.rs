//! Small modules in the text form of the IR, with the real runtime
use super::*;
use tanda_core::{Change, Need};
use tanda_ir::parse;

struct Nobody;
impl Host for Nobody {
    fn call(&self, _: &str, _: &[Value], _: &[Type]) -> Result<Value, Error> {
        Ok(Value::Unit)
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

/// Runs a module whose blocks are `k0`, texts, and `k1`, lists of Int.
fn runs(text: &str, result: &Type, limits: &Limits, options: &Options) -> (Result<Value, Error>, u64) {
    let text = format!("layout l0 8 {{ int @0 }}\nblock k0 text\nblock k1 list l0\nsite 0 4 9 f0\n{text}");
    let module = parse(&text).unwrap_or_else(|e| panic!("{e:?}"));
    let mut tables = tanda_layout::Tables::default();
    for ty in [Type::Str, Type::List(Box::new(Type::Int)), Type::Int] {
        tables.types.id(&ty);
    }
    let compiled = Compiled::of(Lowered { module, tables }, result, options, limits).unwrap();
    stack::with_enough(|end| compiled.run(end, &Nobody, limits, options)).unwrap()
}

fn llvm_too() -> bool {
    crate::llvm::SUPPORTED && std::env::var_os(crate::llvm::CLANG).is_some()
}

/// In both ways, which have to agree
fn both(text: &str, result: Type, limits: &Limits) -> (Result<Value, Error>, u64) {
    let slow = runs(text, &result, limits, &Options { engine: Engine::Interpreter, ..Options::default() });
    if cfg!(target_arch = "x86_64") {
        assert_eq!(runs(text, &result, limits, &Options::default()), slow);
    }
    if llvm_too() {
        assert_eq!(runs(text, &result, limits, &Options { engine: Engine::Llvm, ..Options::default() }), slow);
    }
    slow
}

#[test]
fn a_text() {
    let text = r#"
static s0 text k0 "good "
static s1 text k0 "morning"
export f0
func f0 "main" () -> (int, ptr) {
b0:
  v0 = int 0
  v1 = int 1
  v2 = int 2
  v3 = static s0
  v4 = static s1
  v5, v6 = rt text_join(v2, v1, v0, v3, v4)
  ret v5, v6
}"#;
    assert_eq!(both(text, Type::Str, &Limits::default()), (Ok(Value::str("good morning")), 0));
}

const FOREVER: &str = r#"
export f0
func f0 "main" () -> (int, int) {
b0:
  v0 = int 0
  v1 = int 1
  jump b1
b1:
  v2 = step 1
  br v2, b2, b1
b2 cold:
  v3 = rt look(v1, v0)
  v4 = eq v3, v0
  br v4, b1, b3
b3:
  ret v3, v0
}"#;

#[test]
fn limits_of_steps_and_time() {
    let end = both(FOREVER, Type::Int, &Limits { steps: 100_000, ..Limits::default() });
    assert_eq!(end.1, 100_000);
    let error = end.0.unwrap_err();
    assert_eq!((error.to_string().as_str(), error.span.unwrap().start), ("R009 more than 100000 steps", 4));
    let options =
        Options { engine: if cfg!(target_arch = "x86_64") { Engine::Machine } else { Engine::Interpreter }, ..Options::default() };
    let end = runs(FOREVER, &Type::Int, &Limits { seconds: 1, ..Limits::default() }, &options);
    assert_eq!(end.0.unwrap_err().msg, "it took more than 1 s");
}

/// It calls itself without an end, and only the size of the stack stops it.
#[test]
fn the_stack_ends_with_an_error() {
    let text = r#"
export f0
func f0 "main" () -> (int, int) {
b0:
  v0 = int 0
  v1 = enter
  br v1, b1, b2
b1 cold:
  leave
  v2 = rt too_deep(v0)
  ret v2, v0
b2:
  v3, v4 = call f0()
  leave
  ret v3, v4
}"#;
    let error = |limits| both(text, Type::Int, &limits).0.unwrap_err().msg;
    assert_eq!(error(Limits::default()), "more than 1000 calls inside of each other");
    if cfg!(target_arch = "x86_64") {
        let end = runs(text, &Type::Int, &Limits { depth: usize::MAX, ..Limits::default() }, &Options::default());
        assert!(end.0.unwrap_err().msg.ends_with("calls inside of each other"));
    }
}

/// `list_new` has no status, so there is no way back through the code.
#[test]
#[cfg(debug_assertions)]
fn no_memory_leaves_the_code() {
    let text = r#"
export f0
func f0 "main" () -> (int, int) {
b0:
  v0 = int 1
  v1, v2 = call f1(v0)
  ret v1, v2
}
func f1 "more" (int) -> (int, int) {
b0(v0: int):
  jump b1
b1:
  v1 = int 1
  v2 = rt list_new(v1, v0)
  release v2
  jump b1
}"#;
    for engine in [Engine::Interpreter, Engine::Machine].into_iter().chain(llvm_too().then_some(Engine::Llvm)) {
        if engine == Engine::Machine && cfg!(not(target_arch = "x86_64")) {
            continue;
        }
        let options = Options { engine, checks: Checks { keep: true, fail_at: Some(9) }, ..Options::default() };
        let end = runs(text, &Type::Int, &Limits::default(), &options);
        assert_eq!(end.0.unwrap_err().to_string(), "R009 there is no more memory");
    }
}
