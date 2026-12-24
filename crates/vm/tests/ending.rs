//! The end of a run: which libraries are closed, in which order, and on which thread.
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
use tanda_core::foreign::{owed, Closing};
use tanda_core::{hir, Change, End, Error, Extern, Host, Need, Type, Value};
use tanda_vm::{run, run_test, Compiled, Limits, Machine};

/// Its libraries note each call. `fails` ends with an error after it was entered, `refused` before, and `panics` is a mistake of a host.
#[derive(Default)]
struct Noted {
    calls: Mutex<Vec<(String, ThreadId)>>,
    ends: Mutex<Vec<End>>,
}

impl Noted {
    fn note(&self, what: &str) {
        self.calls.lock().unwrap().push((what.into(), std::thread::current().id()));
    }
    /// What happened, and all of it on one thread
    fn said(&self) -> String {
        let calls = self.calls.lock().unwrap();
        assert!(calls.iter().all(|(_, thread)| *thread == calls[0].1), "{calls:?}");
        calls.iter().map(|(name, _)| &**name).collect::<Vec<_>>().join(" ")
    }
}

impl Host for Noted {
    fn call(&self, _: &str, _: &[Value], _: &[Type]) -> Result<Value, Error> {
        Ok(Value::Unit)
    }
    fn foreign(&self, function: &Extern, _: &mut [Value]) -> Result<Value, Error> {
        if function.name.ends_with("refused") {
            return Err(Error::new("R001", "before it"));
        }
        function.enter();
        self.note(&function.name);
        assert!(!function.name.ends_with("panics"), "a mistake");
        match function.name.ends_with("fails") {
            true => Err(Error::new("R001", "the result does not fit")),
            false => Ok(Value::Unit),
        }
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
    fn print(&self, line: &str) {
        self.note(line);
    }
    fn end(&self, closing: &[Arc<Closing>], how: End) {
        self.ends.lock().unwrap().push(how);
        for library in owed(closing) {
            let _ = self.foreign(&library.function(), &mut []);
            assert!(!library.is_owed());
        }
    }
}

const LIBRARIES: &str = "needs lib
extern \"./a\" { fn a(); fn a_refused(); fn a_panics(); closing fn a_ends(); }
extern \"./b\" { fn b(); closing fn b_fails(); }
extern \"c\" { fn c(); }
";

fn program(code: &str) -> hir::Program {
    let source = format!("{LIBRARIES}{code}");
    let tree = tanda_syntax::parse(&source).unwrap();
    tanda_check::check(&tree, &source).unwrap_or_else(|e| panic!("{e:?}"))
}

/// The code of the error or an empty text, and what happened
fn ended(code: &str, limits: &Limits) -> (String, String) {
    let host = Noted::default();
    let end = run(&program(code), &host, limits);
    let how = if end.is_ok() { End::Good } else { End::Failed };
    assert_eq!(*host.ends.lock().unwrap(), [how], "{code}");
    (end.err().map_or(String::new(), |e| e.code.to_string()), host.said())
}

#[test]
fn what_was_called_is_closed_after_the_last_code_of_the_program() {
    let all = |code: &str| ended(code, &Limits::default());
    let good = |code: &str| {
        let (error, said) = all(code);
        assert_eq!(error, "", "{code}");
        said
    };
    // The one that was called first is closed last. The one without a `closing fn` is only called.
    assert_eq!(good("a(); b(); c(); a(); print(\"last\");"), "a b c a last b_fails a_ends");
    assert_eq!(good("b(); a();"), "b a a_ends b_fails");
    // Nothing is owed: never called, refused before it was entered, or closed by the program itself.
    assert_eq!(good("print(\"x\")"), "x");
    assert_eq!(good("fn never() { a() }\nprint(\"x\")"), "x");
    assert_eq!(good("try { a_refused() }; print(\"x\")"), "x");
    assert_eq!(good("a(); a_ends(); print(\"x\")"), "a a_ends x");
    assert_eq!(good("a(); a_ends(); b(); a();"), "a a_ends b a a_ends b_fails");
    // The one of the program ends with an error of ours. It was entered, so it is not called again.
    assert_eq!(good("b(); try { b_fails() }; print(\"x\")"), "b b_fails x");
    assert_eq!(all("b(); b_fails()"), ("R001".into(), "b b_fails".into()));
}

#[test]
fn however_the_program_ends() {
    let all = |code: &str| ended(code, &Limits::default());
    let after = |code: &str| ("a a_ends".to_string(), code.to_string());
    let swap = |(code, said): (String, String)| (said, code);
    assert_eq!(swap(all("a(); [1][5];")), after("R002"));
    assert_eq!(swap(all("fn f() { a(); fail(\"no\") }\nf()")), after("R008"));
    assert_eq!(swap(all("fn deep(n: Int) -> Int { deep(n + 1) + 1 }\na(); deep(0)")), after("R009"));
    // It needs no steps and no time of the run.
    assert_eq!(swap(ended("a(); loop { }", &Limits { steps: 50, ..Limits::default() })), after("R009"));
    assert_eq!(swap(ended("a(); loop { }", &Limits { seconds: Some(1), ..Limits::default() })), after("R009"));
    // A program with a thread of its own, for what is nested deeply
    let nested = "fn grow(n: Int, j: Json) -> Json { if n == 0 { j } else { grow(n - 1, [j]) } }\na(); grow(9, 1); [1, 2].par_map(|x| x + 1); print(\"x\")";
    assert_eq!(all(nested), (String::new(), "a x a_ends".into()));
    // A result that nobody can take is an error like the others.
    let grow = "fn grow(n: Int, j: Json) -> Json { if n == 0 { j } else { grow(n - 1, [j]) } }\n";
    let deep = format!("{grow}let j = grow(250, 1); a(); {}j{}", "[".repeat(60), "]".repeat(60));
    assert_eq!(swap(all(&deep)), after("R009"));
}

#[test]
fn also_after_a_panic() {
    let host = Noted::default();
    let p = program("a(); a_panics()");
    let end = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&p, &host, &Limits::default())));
    let said = end.unwrap_err();
    assert_eq!(said.downcast_ref::<&str>(), Some(&"a mistake"));
    assert_eq!((host.said(), host.ends.lock().unwrap().clone()), ("a a_panics a_ends".into(), vec![End::Failed]));
}

#[test]
fn each_test_is_a_run() {
    let p = program("a();\ntest \"one\" { a(); }\ntest \"two\" { print(\"x\"); }\ntest \"three\" { b(); assert false }");
    let host = Noted::default();
    let ends: Vec<bool> = (0..3).map(|i| run_test(&p, i, &host, &Limits::default()).is_ok()).collect();
    assert_eq!((ends, host.ends.lock().unwrap().clone()), (vec![true, true, false], vec![End::Good, End::Good, End::Failed]));
    let calls: Vec<String> = host.calls.lock().unwrap().iter().map(|(name, _)| name.clone()).collect();
    assert_eq!(calls.join(" "), "a a_ends x b b_fails");
}

/// Whoever calls it again and again says itself when it is over.
#[test]
fn a_machine_that_is_kept_closes_nothing() {
    let p = program("a();");
    let (host, code) = (Noted::default(), Compiled::new(&p).unwrap());
    let mut machine = Machine::default();
    for _ in 0..2 {
        machine.run(&code, &host, &Limits::default()).unwrap();
    }
    assert_eq!((host.said(), host.ends.lock().unwrap().len()), ("a a".into(), 0));
    host.end(code.closing(), End::Good);
    assert_eq!(host.said(), "a a a_ends");
}
