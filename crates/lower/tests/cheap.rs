//! Builtins of whole numbers and Floats that are a few instructions are written where they are used. The runtime, which has to make values of
//! the interpreter for a call, is asked only for the error.
mod common;

use common::{same, Out};

/// The calls of the runtime for a builtin that stand in blocks that usually run
fn calls(source: &str) -> usize {
    common::deep(|| {
        let program = common::compiled(source);
        let module = common::lowered(&program, &program.main).module;
        let call = tanda_ir::abi::find("call").unwrap();
        let usual = module.funcs.iter().flat_map(|f| &f.blocks).filter(|b| !b.cold);
        usual.flat_map(|b| &b.insts).filter(|i| matches!(i.op, tanda_ir::Op::Rt(at, _) if at == call)).count()
    })
}

#[test]
fn cheap_builtins_do_not_ask_the_runtime() {
    let whole = "let a = [5, 3]; let x = a[0]; let y = a[1]; ";
    for one in
        ["x.bit_and(y)", "x.bit_or(y)", "x.bit_xor(y)", "x.bit_not()", "x.shl(y)", "x.shr(y)", "x.wrapping_add(y)", "x.wrapping_mul(y)"]
    {
        assert_eq!(calls(&format!("{whole}{one}")), 0, "{one}");
    }
    let broken = "let a = [5.5, 3.0]; let x = a[0]; let y = a[1]; ";
    for one in ["x.floor()", "x.ceil()", "x.round()", "min(x, y)", "max(x, y)"] {
        assert_eq!(calls(&format!("{broken}{one}")), 0, "{one}");
    }
}

#[test]
fn bits_give_what_the_interpreter_gives() {
    let out = same(
        "let all = [0, 1, -1, 2, 5, -5, 63, 0x123456789abcdef, 9223372036854775807, -9223372036854775807 - 1];
for x in all {
  print((x.bit_not(), x.shr(0), x.shr(1), x.shr(63), x.shl(0)));
  for y in all { print((x.bit_and(y), x.bit_or(y), x.bit_xor(y), x.wrapping_add(y), x.wrapping_mul(y))); }
}
let n = [1, 62, 63];
print((n[0].shl(n[1]), (-1).shl(n[2]), 0.shl(n[2]), (-2).shl(n[1])));",
    );
    assert!(out.end.is_ok(), "{out:?}");
}

#[test]
fn a_shift_that_cannot_be_made_is_the_same_error() {
    let fails = |source: &str, words: &str| {
        let Out { end, .. } = same(source);
        let error = end.expect_err(source);
        assert!(error.code == "R001" && error.msg.contains(words), "{source}: {error:?}");
    };
    for by in ["64", "-1", "9223372036854775807", "-9223372036854775807 - 1", "4294967296"] {
        fails(&format!("let a = [1, {by}]; a[0].shl(a[1])"), "a shift goes 0 to 63 bits");
        fails(&format!("let a = [1, {by}]; a[0].shr(a[1])"), "a shift goes 0 to 63 bits");
    }
    for (x, by) in [("1", "63"), ("2", "62"), ("-3", "62"), ("9223372036854775807", "1"), ("-1 - 9223372036854775807", "1")] {
        fails(&format!("let a = [{x}, {by}]; a[0].shl(a[1])"), "does not fit in Int");
    }
}

#[test]
fn floats_round_and_compare_like_the_interpreter() {
    let out = same(
        "let zero = [0.0][0];
let nan = zero / zero;
let all = [0.0, -0.0, 0.3, -0.3, 0.5, -0.5, 1.5, -1.5, 2.5, -2.5, 3.0, -3.0, 0.49999999999999994, -0.49999999999999994,
  4503599627370495.5, -4503599627370495.5, 4503599627370497.0, -4503599627370497.0, 9223372036854774784.0, -9223372036854775808.0];
for x in all { print((x.floor(), x.ceil(), x.round())); }
let odd = all + [nan, -nan, 1.0 / zero, -1.0 / zero];
for x in odd {
  for y in odd { print((min(x, y), max(x, y))); }
}",
    );
    assert!(out.end.is_ok(), "{out:?}");
}

#[test]
fn a_float_that_no_int_holds_is_the_same_error() {
    for x in ["9223372036854775808.0", "-9223372036854777856.0", "1e300", "1.0 / [0.0][0]", "-1.0 / [0.0][0]", "[0.0][0] / 0.0"] {
        for how in ["floor", "ceil", "round"] {
            let source = format!("let a = [{x}]; a[0].{how}()");
            let error = same(&source).end.expect_err(&source);
            assert_eq!(error.code, "R001", "{source}: {error:?}");
        }
    }
}

/// These are called in the runtime, which does them on the words as they stand.
#[test]
fn math_of_the_runtime_gives_what_the_interpreter_gives() {
    let out = same(
        "let zero = [0.0][0];
let all = [0.0, -0.0, 0.5, -2.5, 3.0, 710.0, 1e300, 1.0 / zero, -1.0 / zero, zero / zero];
for x in all {
  print((x.sin(), x.cos(), x.tan(), x.ln(), x.log2(), x.log10(), x.exp()));
  for y in all { print((x.atan2(y), x.pow(y))); }
}
let n = [0, 1, -1, 2, -3];
for x in n { print((x.pow(0), x.pow(1), x.pow(2), x.pow(31))); }
let big = [4294967296, 4294967297];
print((n[0].pow(big[0]), n[1].pow(big[0]), n[2].pow(big[0]), n[2].pow(big[1])));",
    );
    assert!(out.end.is_ok(), "{out:?}");
    for (x, e) in [("2", "63"), ("3", "4294967296"), ("2", "-1")] {
        let source = format!("let a = [{x}, {e}]; a[0].pow(a[1])");
        assert_eq!(same(&source).end.expect_err(&source).code, "R001", "{source}");
    }
}
