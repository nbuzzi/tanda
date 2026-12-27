//! Tests for the VM debugger: zero Op::Stop when off, breakpoints, stepping, stack frames, and variable inspection.
use std::collections::HashSet;
use tanda_core::{Change, Error, Host, Need, Type, Value};
use tanda_vm::{count_stop_ops, debug, stop_points, DebugFrame, DebugState, Limits, Next, Watch};

struct Quiet;
impl Host for Quiet {
    fn call(&self, _name: &str, _args: &[Value], _types: &[Type]) -> Result<Value, Error> {
        Err(Error::new("R011", "not allowed in test"))
    }
    fn declare(&self, _needs: &[Need]) -> Result<(), Error> {
        Ok(())
    }
    fn savepoint(&self) -> usize {
        0
    }
    fn rollback(&self, _savepoint: usize) -> Result<(), Error> {
        Ok(())
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        Ok(vec![])
    }
    fn print(&self, _line: &str) {}
}

fn check(source: &str) -> tanda_core::hir::Program {
    let ast = tanda_syntax::parse(source).expect("parse");
    tanda_check::check(&ast, source).expect("check")
}

#[derive(Default)]
struct ScriptedWatch {
    breakpoints: HashSet<usize>,
    mode: Mode,
    target_depth: usize,
    last_line: usize,
    stops: Vec<(usize, usize, Vec<DebugFrame>)>,
    actions: Vec<Action>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Mode {
    #[default]
    Continue,
    StepIn,
    StepOver,
    StepOut,
}

#[derive(Clone, Copy)]
enum Action {
    Continue,
    StepIn,
    StepOver,
    StepOut,
    Stop,
}

impl Watch for ScriptedWatch {
    fn stop(&mut self, _at: u32, state: &DebugState) -> Next {
        let should_pause = match self.mode {
            Mode::Continue => self.breakpoints.contains(&state.line),
            Mode::StepIn => state.line != self.last_line || state.depth != self.target_depth,
            Mode::StepOver => state.depth <= self.target_depth && (state.line != self.last_line || state.depth < self.target_depth),
            Mode::StepOut => state.depth < self.target_depth,
        };
        if !should_pause {
            return Next::Go;
        }
        self.stops.push((state.line, state.depth, state.frames.clone()));
        let action = if self.actions.is_empty() { Action::Continue } else { self.actions.remove(0) };
        self.last_line = state.line;
        self.target_depth = state.depth;
        match action {
            Action::Continue => {
                self.mode = Mode::Continue;
                Next::Go
            }
            Action::StepIn => {
                self.mode = Mode::StepIn;
                Next::Go
            }
            Action::StepOver => {
                self.mode = Mode::StepOver;
                Next::Go
            }
            Action::StepOut => {
                self.mode = Mode::StepOut;
                Next::Go
            }
            Action::Stop => Next::End,
        }
    }
}

#[test]
fn debug_off_emits_zero_stop_ops() {
    let source = r#"
fn add(a: Int, b: Int) -> Int {
    let sum = a + b;
    sum
}
let x = add(2, 3);
let y = x * 10;
y
"#;
    let program = check(source);
    assert_eq!(count_stop_ops(&program).unwrap(), 0, "debug == false must emit zero Op::Stop instructions");
    let stops = stop_points(&program, source).unwrap();
    assert!(!stops.is_empty(), "debug == true must emit stop points");
}

#[test]
fn breakpoint_and_variable_inspection() {
    let source = r#"let x = 10;
let y = x + 5;
let name = "tanda";
y"#;
    let program = check(source);
    let mut watch = ScriptedWatch {
        breakpoints: [3].into_iter().collect(),
        actions: vec![Action::Continue],
        ..Default::default()
    };
    let result = debug(&program, source, &Quiet, &Limits::default(), &mut watch).unwrap();
    assert_eq!(result, Value::Int(15));
    assert_eq!(watch.stops.len(), 1);
    let (line, depth, frames) = &watch.stops[0];
    assert_eq!(*line, 3);
    assert_eq!(*depth, 0);
    let vars = &frames[0].vars;
    assert!(vars.iter().any(|v| v.name == "x" && v.type_name == "Int" && v.value_text == "10"), "{vars:?}");
    assert!(vars.iter().any(|v| v.name == "y" && v.type_name == "Int" && v.value_text == "15"), "{vars:?}");
}

#[test]
fn step_in_over_out_and_call_stack() {
    let source = r#"fn inner(n: Int) -> Int {
    let doubled = n * 2;
    doubled
}
let a = inner(7);
let b = a + 1;
b"#;
    let program = check(source);
    let mut watch = ScriptedWatch {
        breakpoints: [5].into_iter().collect(),
        actions: vec![Action::StepIn, Action::StepOver, Action::StepOut, Action::Continue],
        ..Default::default()
    };
    let result = debug(&program, source, &Quiet, &Limits::default(), &mut watch).unwrap();
    assert_eq!(result, Value::Int(15));
    assert!(watch.stops.len() >= 3, "expected breakpoint + step in + step over/out, got {:?}", watch.stops);
    // First stop at line 5 (call site), depth 0
    assert_eq!(watch.stops[0].0, 5);
    assert_eq!(watch.stops[0].1, 0);
    // Second stop stepped into `inner`, depth 1, 2 frames in stack
    assert_eq!(watch.stops[1].1, 1);
    assert_eq!(watch.stops[1].2.len(), 2);
    assert_eq!(watch.stops[1].2[0].fn_name, "inner");
    assert_eq!(watch.stops[1].2[0].vars.iter().find(|v| v.name == "n").map(|v| v.value_text.as_str()), Some("7"));
    // Step out returned to caller depth 0
    assert!(watch.stops.iter().skip(2).any(|(line, depth, _)| *depth == 0 && *line >= 6), "{:?}", watch.stops);
}

#[test]
fn stop_terminates_cleanly() {
    let source = "let a = 1;\nlet b = 2;\nb";
    let program = check(source);
    let mut watch = ScriptedWatch {
        breakpoints: [1].into_iter().collect(),
        actions: vec![Action::Stop],
        ..Default::default()
    };
    let err = debug(&program, source, &Quiet, &Limits::default(), &mut watch).unwrap_err();
    assert_eq!(err.code, "R009");
}
