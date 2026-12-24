// Random programs that call libraries, against the rule of SPEC section 5: closing N SEED
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
use tanda_core::foreign::{owed, Closing};
use tanda_core::{Change, End, Error, Extern, Host, Need, Type, Value};
use tanda_vm::{run_counted, Limits};
#[derive(Default)]
struct Noted { calls: Mutex<Vec<String>>, threads: Mutex<Vec<ThreadId>>, ends: Mutex<usize>, how: Mutex<Option<End>> }
impl Host for Noted {
    fn call(&self, _: &str, _: &[Value], _: &[Type]) -> Result<Value, Error> { Ok(Value::Unit) }
    fn foreign(&self, f: &Extern, _: &mut [Value]) -> Result<Value, Error> {
        if f.name.ends_with("refused") { return Err(Error::new("R001", "before it")); }
        f.enter();
        self.threads.lock().unwrap().push(std::thread::current().id());
        self.calls.lock().unwrap().push(f.name.to_string());
        if f.name.ends_with("panics") { panic!("a mistake") }
        if f.name.ends_with("fails") { Err(Error::new("R001", "does not fit")) } else { Ok(Value::Unit) }
    }
    fn declare(&self, _: &[Need]) -> Result<(), Error> { Ok(()) }
    fn savepoint(&self) -> usize { 0 }
    fn rollback(&self, _: usize) -> Result<(), Error> { Ok(()) }
    fn commit(&self) -> Result<Vec<Change>, Error> { Ok(vec![]) }
    fn print(&self, _: &str) {}
    fn end(&self, closing: &[Arc<Closing>], how: End) {
        *self.how.lock().unwrap() = Some(how);
        *self.ends.lock().unwrap() += 1;
        for l in owed(closing) { let _ = self.foreign(&l.function(), &mut []); }
    }
}
struct Rng(u64);
impl Rng { fn n(&mut self, n: usize) -> usize { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; ((self.0 >> 9) % n as u64) as usize } }
/// What was called, and the libraries that are owed, the first one first
#[derive(Default, Clone)]
struct Model { calls: Vec<String>, owed: Vec<usize> }
const NAMES: [&str; 4] = ["a", "b", "c", "d"];
impl Model {
    fn enter(&mut self, lib: usize, name: &str) {
        self.calls.push(name.into());
        if name.ends_with("bye_fails") || name.ends_with("bye") { self.owed.retain(|l| *l != lib) }
        else if lib != 2 && !self.owed.contains(&lib) { self.owed.push(lib) }
    }
}
const HEAD: &str = "needs lib
extern \"./a\" { fn a(); fn a_refused(); fn a_fails(); fn a_panics(); closing fn a_bye(); }
extern \"./b\" { fn b(); closing fn b_bye_fails(); }
extern \"c\" { fn c(); }
extern \"d\" { fn d(); }
extern \"./b\" { fn b_fails(); }
extern \"d\" { closing fn d_bye() -> i32; fn d_fails(); }
fn go_a() { a(); }
fn go_b() -> Int { b(); 1 }
";
fn stmt(r: &mut Rng, m: &mut Model, deep: usize) -> String {
    let lib = r.n(4); let l = NAMES[lib];
    match r.n(if deep > 2 { 8 } else { 14 }) {
        0..=3 => { m.enter(lib, l); format!("{l}(); ") }
        4 => match lib {
            0 | 3 => { let n = format!("{l}_bye"); m.enter(lib, &n); if lib == 3 { "let _x = d_bye(); ".into() } else { format!("{n}(); ") } }
            1 => { m.enter(1, "b_bye_fails"); "try { b_bye_fails() }; ".into() }
            _ => { m.enter(2, "c"); "let f = c; f(); ".into() }
        },
        5 => "try { a_refused() }; ".into(),
        6 => { let lib = [0, 1, 3][r.n(3)]; let n = format!("{}_fails", NAMES[lib]); m.enter(lib, &n); format!("try {{ {n}() }}; ") }
        7 => { m.enter(0, "a"); m.enter(1, "b"); "go_a(); go_b(); ".into() }
        8 => { let mut s = String::from("try { "); for _ in 0..r.n(3) + 1 { s += &stmt(r, m, deep + 1); } s + "[0][3]; }; " }
        9 => { let mut one = r.0; let n = r.n(3) + 1; let mut s = String::new(); for _ in 0..n { r.0 = one; s = stmt(r, m, deep + 1); } one = r.0; r.0 = one; format!("for i in 0..{n} {{ {s}}} ") }
        10 => format!("if false {{ {}}} ", { let mut other = m.clone(); stmt(r, &mut other, deep + 1) }),
        11 => "[1, 2, 3].par_map(|x| x + 1); ".into(),
        12 => { m.enter(1, "b"); m.enter(1, "b"); "[1, 2].map(|x| go_b()); ".into() }
        _ => { m.enter(0, "a"); "let g = || a(); g(); ".into() }
    }
}
fn main() {
    let a: Vec<u64> = std::env::args().skip(1).map(|s| s.parse().unwrap()).collect();
    std::panic::set_hook(Box::new(|_| {}));
    let mut r = Rng(a[1] * 7919 + 13); let (mut bad, mut kinds) = (0, [0usize; 7]);
    let mut refused = 0;
    for _ in 0..a[0] {
        let mut m = Model::default(); let mut code = String::from(HEAD);
        for _ in 0..r.n(7) { code += &stmt(&mut r, &mut m, 0); }
        let end = r.n(7); kinds[end] += 1;
        let (last, want) = match end { 0 | 1 => ("1", ""), 2 => ("[0][3];", "R002"), 3 => ("fail(\"no\");", "R008"), 4 => ("fn deep(n: Int) -> Int { deep(n + 1) + 1 }\ndeep(0)", "R009"), 5 => ("loop { }", "R009"), _ => { m.enter(0, "a_panics"); ("a_panics();", "panic") } };
        code += "\n"; code += last;
        let tree = match tanda_syntax::parse(&code) { Ok(t) => t, Err(e) => { refused += 1; if refused < 3 { println!("REFUSED {e:?}\n{code}") } continue } };
        let p = match tanda_check::check(&tree, &code) { Ok(p) => p, Err(e) => { refused += 1; if refused < 3 { println!("REFUSED {e:?}\n{code}") } continue } };
        let mut wanted = m.calls.clone(); for l in m.owed.iter().rev() { wanted.push(["a_bye", "b_bye_fails", "", "d_bye"][*l].into()) }
        // twice: the marks of the first run may not change the second one
        for turn in 0..2 {
            let host = Noted::default(); let limits = Limits { steps: 100_000, ..Limits::default() };
            let got = catch_unwind(AssertUnwindSafe(|| run_counted(&p, &host, &limits).0));
            let got = match &got { Err(_) => "panic", Ok(Ok(_)) => "", Ok(Err(e)) => e.code };
            let calls = host.calls.lock().unwrap().clone(); let threads = host.threads.lock().unwrap();
            let how = if want.is_empty() { End::Good } else { End::Failed };
            if *host.how.lock().unwrap() != Some(how) || got != want || calls != wanted || *host.ends.lock().unwrap() != 1 || threads.windows(2).any(|w| w[0] != w[1]) || !owed(&p.closing).is_empty() {
                bad += 1; if bad < 4 { println!("WRONG turn {turn} got {got:?} {calls:?}\n want {want:?} {wanted:?}\n{code}") }
            }
        }
    }
    println!("RESULT closing: {} programs, ends {kinds:?}, refused {refused}, WRONG {bad}", a[0]);
}
