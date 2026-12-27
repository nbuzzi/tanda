//! What a program means, tested with programs made by hand.
mod common;
use common::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;
use tanda_core::hir::{Expr, ExprKind, Func, Part, Pat, Step};
use tanda_core::{Change, Error, Extern, Host, Need, Type, Value};
use tanda_vm::{run, run_test, Limits};

fn eval(slots: u32, main: Vec<Expr>) -> Result<Value, Error> {
    eval_with(vec![], slots, main)
}
fn eval_with(funcs: Vec<Func>, slots: u32, main: Vec<Expr>) -> Result<Value, Error> {
    run(&program(funcs, slots, main), &Memory::default(), &Limits::default())
}
fn ok(slots: u32, main: Vec<Expr>) -> Value {
    eval(slots, main).unwrap()
}
fn shown(slots: u32, main: Vec<Expr>) -> String {
    format!("{:?}", ok(slots, main))
}
fn code(result: Result<Value, Error>) -> &'static str {
    result.unwrap_err().code
}
fn li() -> Type {
    list_of(Int)
}
fn nums(xs: &[i64]) -> Expr {
    e(ExprKind::List(xs.iter().map(|x| int(*x)).collect()), li())
}
fn push(slot: u32, value: Expr) -> Expr {
    change("list.push", slot, vec![], vec![value], Unit)
}
fn at(x: Expr) -> Step {
    Step::Index(x)
}
fn seq(items: Vec<Expr>) -> Expr {
    common::run(items)
}
fn one(params: u32, body: Expr) -> Expr {
    lambda(params, vec![], params, body)
}
fn to_json(a: Expr) -> Expr {
    e(ExprKind::ToJson(Box::new(a)), Json)
}

#[test]
fn whole_numbers_are_checked() {
    let max = || int(i64::MAX);
    let min = || int(i64::MIN);
    for (op, a, b) in [
        (Add, max(), int(1)),
        (Sub, min(), int(1)),
        (Sub, int(0), min()),
        (Mul, max(), int(2)),
        (Div, min(), int(-1)),
        (Div, int(1), int(0)),
        (Rem, int(1), int(0)),
    ] {
        // Once with constants, and once with both in variables.
        let whole = bin(op, a.clone(), b.clone());
        let span = whole.span;
        let error = eval(0, vec![whole]).unwrap_err();
        assert_eq!((error.code, error.span), ("R001", Some(span)), "{error}");
        assert_eq!(code(eval(2, vec![set(0, a), set(1, b), bin(op, i(0), i(1))])), "R001");
    }
    assert_eq!(ok(0, vec![bin(Rem, min(), int(-1))]), Value::Int(0));
    assert_eq!(ok(0, vec![bin(Div, int(-7), int(2))]), Value::Int(-3));
    assert_eq!(ok(0, vec![bin(Rem, int(-7), int(2))]), Value::Int(-1));
    assert_eq!(code(eval(0, vec![neg(min())])), "R001");
    let error = eval(0, vec![bin(Sub, min(), int(1))]).unwrap_err();
    assert_eq!(error.msg, "-9223372036854775808 - 1 does not fit in Int");
}

#[test]
fn floats_follow_ieee() {
    let nan = || bin(Div, float(0.0), float(0.0));
    for op in [Lt, Le, Gt, Ge, Eq] {
        assert_eq!(ok(0, vec![bin(op, nan(), nan())]), Value::Bool(false));
        assert_eq!(ok(0, vec![not(bin(op, nan(), float(1.0)))]), Value::Bool(true));
        assert_eq!(ok(0, vec![iff(bin(op, nan(), float(1.0)), int(1), int(2))]), Value::Int(2));
    }
    assert_eq!(ok(0, vec![bin(Ne, nan(), nan())]), Value::Bool(true));
    assert_eq!(ok(0, vec![bin(Div, float(1.0), float(0.0))]), Value::Float(f64::INFINITY));
    assert_eq!(ok(0, vec![bin(Rem, float(-7.5), float(2.0))]), Value::Float(-1.5));
    // Inside of a tuple too.
    let pair = |x: Expr| tuple(vec![x, int(1)]);
    assert_eq!(ok(0, vec![bin(Lt, pair(nan()), pair(float(1.0)))]), Value::Bool(false));
    assert_eq!(ok(0, vec![bin(Lt, pair(float(-0.0)), pair(float(0.0)))]), Value::Bool(false));
    assert_eq!(ok(0, vec![e(ExprKind::IntToFloat(Box::new(int(3))), Float)]), Value::Float(3.0));
}

#[test]
fn comparisons_in_every_form() {
    for (a, b) in [(1, 2), (2, 2), (3, 2)] {
        for (op, want) in [(Lt, a < b), (Le, a <= b), (Gt, a > b), (Ge, a >= b), (Eq, a == b), (Ne, a != b)] {
            let forms = [
                bin(op, i(0), i(1)),
                bin(op, i(0), int(b)),
                bin(op, int(a), i(1)),
                bin(op, int(a), int(b)),
                bin(op, text(&a.to_string()), text(&b.to_string())),
                bin(op, nums(&[7, a]), nums(&[7, b])),
                bin(op, e(ExprKind::IntToFloat(Box::new(i(0))), Float), float(b as f64)),
            ];
            for form in forms {
                assert_eq!(ok(2, vec![set(0, int(a)), set(1, int(b)), form.clone()]), Value::Bool(want), "{a} {op:?} {b}");
                assert_eq!(ok(2, vec![set(0, int(a)), set(1, int(b)), iff(not(form), int(0), int(1))]), Value::Int(want as i64));
            }
        }
    }
    assert_eq!(ok(0, vec![bin(Lt, nums(&[1]), nums(&[1, 0]))]), Value::Bool(true));
}

#[test]
fn and_or_stop_early() {
    let boom = || bin(Eq, bin(Div, int(1), int(0)), int(1));
    assert_eq!(ok(0, vec![bin(And, boolean(false), boom())]), Value::Bool(false));
    assert_eq!(ok(0, vec![bin(Or, boolean(true), boom())]), Value::Bool(true));
    assert_eq!(code(eval(0, vec![bin(Or, boolean(false), boom())])), "R001");
    for n in 0..8 {
        let b = |k: u32| boolean(n >> k & 1 == 1);
        let (x, y, z) = (n & 1 == 1, n >> 1 & 1 == 1, n >> 2 & 1 == 1);
        let v = |k| v(k, Bool);
        for (form, want) in [
            (bin(Or, bin(And, v(0), v(1)), v(2)), x && y || z),
            (bin(And, v(0), bin(Or, v(1), v(2))), x && (y || z)),
            (not(bin(And, not(v(0)), bin(Or, v(1), not(v(2))))), x || !(y || !z)),
        ] {
            let with = |last: Expr| ok(3, vec![set(0, b(0)), set(1, b(1)), set(2, b(2)), last]);
            assert_eq!(with(form.clone()), Value::Bool(want));
            assert_eq!(with(iff(form, int(1), int(0))), Value::Int(want as i64));
        }
    }
    // The result goes to a variable that the second part reads.
    let main = vec![set(0, boolean(true)), assign(0, vec![], None, bin(Or, boolean(false), v(0, Bool))), v(0, Bool)];
    assert_eq!(ok(1, main), Value::Bool(true));
}

#[test]
fn values_are_copied() {
    // let a = [1]; let b = a; b.push(2); (a, b)
    let main = vec![set(0, nums(&[1])), set(1, v(0, li())), push(1, int(2)), tuple(vec![v(0, li()), v(1, li())])];
    assert_eq!(shown(2, main), "([1], [1, 2])");
    let main = vec![
        set(0, e(ExprKind::Record(vec![int(1), int(2)]), point())),
        set(1, v(0, point())),
        assign(1, vec![Step::Field(0)], Some(Add), int(10)),
        list(vec![v(0, point()), v(1, point())]),
    ];
    assert_eq!(shown(2, main), "[P { x: 1, y: 2 }, P { x: 11, y: 2 }]");
    // xs = [xs[1], xs[0]]
    let xs = |k| index(v(0, li()), int(k), Int);
    let main = vec![set(0, nums(&[1, 2])), assign(0, vec![], None, list(vec![xs(1), xs(0)])), v(0, li())];
    assert_eq!(shown(1, main), "[2, 1]");
}

#[test]
fn a_value_is_read_before_a_later_part_changes_it() {
    // x + { x = 5; x }
    let main = vec![set(0, int(1)), bin(Add, i(0), block(vec![assign(0, vec![], None, int(5)), i(0)]))];
    assert_eq!(ok(1, main), Value::Int(6));
    // xs == { xs.push(1); xs }
    let xs = || v(0, li());
    let main = vec![set(0, nums(&[1])), bin(Eq, xs(), block(vec![push(0, int(1)), xs()]))];
    assert_eq!(ok(1, main), Value::Bool(false));
    // xs == same(xs), where the second read is the last one and takes the value
    let same = func("same", 1, 1, v(0, li()));
    let main = vec![set(0, nums(&[1])), bin(Eq, xs(), call(0, vec![xs()], li()))];
    assert_eq!(eval_with(vec![same.clone()], 1, main).unwrap(), Value::Bool(true));
    let main = vec![set(0, nums(&[1, 2])), index(xs(), block(vec![set(1, call(0, vec![xs()], li())), int(1)]), Int)];
    assert_eq!(eval_with(vec![same], 2, main).unwrap(), Value::Int(2));
    // A guard that changes what is matched
    let guard = block(vec![assign(0, vec![], None, nums(&[9])), boolean(false)]);
    let arms = vec![(Pat::Bind(1), Some(guard), v(1, li())), (Pat::Bind(2), None, v(2, li()))];
    assert_eq!(shown(3, vec![set(0, nums(&[1])), matching(xs(), arms)]), "[1]");
}

#[test]
fn the_last_read_in_a_loop_does_not_take_the_value() {
    let len = func("len", 1, 1, lib("list.len", vec![v(0, li())], Int));
    let body = vec![add_to(1, call(0, vec![v(0, li())], Int))];
    let main = vec![set(0, nums(&[1, 2])), set(1, int(0)), each(Pat::Bind(2), range(int(0), int(3)), body), i(1)];
    assert_eq!(eval_with(vec![len], 3, main).unwrap(), Value::Int(6));
    // xs = add(xs, i), and the same inside of a try that fails: xs keeps its value.
    let add = func("add", 2, 2, bin(Add, v(0, li()), list(vec![bin(Div, int(6), i(1))])));
    let step = |x: i64| assign(0, vec![], None, call(0, vec![v(0, li()), int(x)], li()));
    let main = vec![set(0, nums(&[1])), step(2), step(3), attempt(seq(vec![step(0)])), v(0, li())];
    assert_eq!(format!("{:?}", eval_with(vec![add], 1, main).unwrap()), "[1, 3, 2]");
}

#[test]
fn a_loop_sees_the_list_as_it_was() {
    let grow = push(0, bin(Mul, i(1), int(10)));
    let main = vec![set(0, nums(&[1, 2, 3])), each(Pat::Bind(1), v(0, li()), vec![grow]), v(0, li())];
    assert_eq!(shown(2, main), "[1, 2, 3, 10, 20, 30]");
}

#[test]
fn loops_over_everything() {
    let collect = |pat: Pat, over: Expr, item: Expr| {
        let ty = item.ty.clone();
        shown(4, vec![set(0, empty(ty.clone())), each(pat, over, vec![push(0, item)]), v(0, list_of(ty))])
    };
    let upto = |to: i64| {
        let kind = ExprKind::Range { from: Box::new(int(to.min(1))), to: Box::new(int(to)), inclusive: true };
        e(kind, Type::Range)
    };
    assert_eq!(collect(Pat::Bind(1), range(int(2), int(5)), i(1)), "[2, 3, 4]");
    assert_eq!(collect(Pat::Bind(1), range(int(5), int(2)), i(1)), "[]");
    assert_eq!(collect(Pat::Bind(1), ints(int(0), int(2)), i(1)), "[0, 1]");
    assert_eq!(collect(Pat::Bind(1), upto(3), i(1)), "[1, 2, 3]");
    assert_eq!(collect(Pat::Bind(1), text("añ😀"), v(1, Str)), r#"["a", "ñ", "😀"]"#);
    let m = || map(Str, Int, vec![(text("b"), int(1)), (text("a"), int(2)), (text("b"), int(3))]);
    let pair = Pat::Tuple(vec![Pat::Bind(1), Pat::Bind(2)]);
    assert_eq!(collect(pair, m(), tuple(vec![i(2), v(1, Str)])), r#"[(3, "b"), (2, "a")]"#);
    assert_eq!(collect(Pat::Bind(1), m(), v(1, Type::Tuple(vec![Str, Int]))), r#"[("b", 3), ("a", 2)]"#);
    assert_eq!(code(eval(1, vec![each(Pat::Any, upto(i64::MAX), vec![])])), "R001");
    assert_eq!(code(eval(1, vec![each(Pat::Bind(0), to_json(text("x")), vec![])])), "R004");
}

#[test]
fn leaving_from_anywhere() {
    // for x in 0..10 { let t = [x]; if x == 2 { continue }; if x == 5 { break }; xs.push(x) }
    let stop = |x: i64, kind| when(bin(Eq, i(1), int(x)), leave(kind));
    let body = || vec![set(2, list(vec![i(1)])), stop(2, ExprKind::Continue(0)), stop(5, ExprKind::Break(0)), push(0, i(1))];
    let main = vec![set(0, empty(Int)), each(Pat::Bind(1), range(int(0), int(10)), body()), v(0, li())];
    assert_eq!(shown(3, main), "[0, 1, 3, 4]");
    let slow = [vec![add_to(1, int(1))], body()].concat();
    let main = vec![set(0, empty(Int)), set(1, int(-1)), whilst(boolean(true), slow), v(0, li())];
    assert_eq!(shown(3, main), "[0, 1, 3, 4]");
    // From inside of a try: its handler is gone, so an error after the loop is not caught.
    let inside = attempt(seq(vec![leave(ExprKind::Break(0))]));
    let main = vec![whilst(boolean(true), vec![inside]), bin(Div, int(1), int(0))];
    assert_eq!(code(eval(1, main)), "R001");
    // Two loops at once, over a list of lists and a text, from inside of a try
    let (add, again) = (push(0, v(2, Str)), attempt(seq(vec![leave(ExprKind::Continue(1))])));
    let inner =
        each(Pat::Bind(2), text("ñb"), vec![add, when(bin(Eq, index(v(1, li()), int(0), Int), int(1)), again), leave(ExprKind::Break(1))]);
    let outer = each(Pat::Bind(1), list(vec![nums(&[1]), nums(&[1, 1]), nums(&[2]), nums(&[1])]), vec![inner]);
    assert_eq!(shown(3, vec![set(0, empty(Str)), outer, v(0, list_of(Str))]), r#"["ñ", "ñ", "ñ"]"#);
    // return inside of an operand, and inside of a try and two loops
    let deep = whilst(boolean(true), vec![each(Pat::Bind(1), nums(&[4]), vec![attempt(seq(vec![give(i(1))]))])]);
    let early = bin(Add, int(1), iff(bin(Gt, i(0), int(0)), give(int(7)), int(1)));
    let f = func("f", 1, 2, block(vec![early, deep, int(0)]));
    let main = vec![tuple(vec![call(0, vec![int(1)], Int), call(0, vec![int(0)], Int)])];
    assert_eq!(format!("{:?}", eval_with(vec![f], 0, main).unwrap()), "(7, 4)");
}

#[test]
fn places_that_change() {
    let ll = list_of(li());
    // grid[1][-1] = 9; grid[0][0] += 5
    let main = vec![
        set(0, list(vec![nums(&[1, 2]), nums(&[3, 4])])),
        set(1, v(0, ll.clone())),
        assign(0, vec![at(int(1)), at(int(-1))], None, int(9)),
        assign(0, vec![at(int(0)), at(int(0))], Some(Add), int(5)),
        tuple(vec![v(0, ll.clone()), v(1, ll)]),
    ];
    assert_eq!(shown(2, main), "([[6, 2], [3, 9]], [[1, 2], [3, 4]])");
    let bad = assign(0, vec![at(int(2)), at(int(0))], None, int(1));
    assert_eq!(code(eval(1, vec![set(0, list(vec![nums(&[1])])), bad])), "R002");

    // Maps: setting adds a key, += needs it.
    let key = |k: &str| at(text(k));
    let start = || set(0, map(Str, li(), vec![(text("a"), nums(&[1]))]));
    let main = vec![
        start(),
        assign(0, vec![key("b")], None, nums(&[2])),
        change("list.push", 0, vec![key("a")], vec![int(5)], Unit),
        assign(0, vec![key("b")], Some(Add), nums(&[3])),
        v(0, map_of(Str, li())),
    ];
    assert_eq!(shown(1, main), r#"{"a": [1, 5], "b": [2, 3]}"#);
    let error = eval(1, vec![start(), assign(0, vec![key("x")], Some(Add), nums(&[]))]).unwrap_err();
    assert_eq!(error.to_string(), r#"R002 no key "x" in {a}"#);

    // The parts of the place run before the value, once.
    let count = |x: Expr| block(vec![add_to(1, int(1)), x]);
    let main = vec![
        set(0, nums(&[0, 0, 0])),
        set(1, int(0)),
        assign(0, vec![at(count(i(1)))], Some(Add), bin(Add, count(i(1)), int(10))),
        v(0, li()),
    ];
    assert_eq!(shown(2, main), "[0, 12, 0]");
}

#[test]
fn a_failed_change_leaves_the_variable() {
    for bad in [change("list.remove", 0, vec![], vec![int(9)], Int), assign(0, vec![at(int(5))], None, int(1))] {
        assert_eq!(shown(1, vec![set(0, nums(&[1])), attempt(seq(vec![bad])), v(0, li())]), "[1]");
    }
}

#[test]
fn reading_parts() {
    let xs = || nums(&[1, 2, 3]);
    let part = |a: Expr, from: i64, to: i64| {
        let ty = a.ty.clone();
        e(ExprKind::Slice(Box::new(a), Box::new(range(int(from), int(to)))), ty)
    };
    assert_eq!(ok(0, vec![index(xs(), int(-1), Int)]), Value::Int(3));
    let error = eval(0, vec![index(xs(), int(3), Int)]).unwrap_err();
    assert_eq!(error.to_string(), "R002 no item 3 in a list of 3");
    for bad in [-4, i64::MIN, i64::MAX] {
        assert_eq!(code(eval(0, vec![index(xs(), int(bad), Int)])), "R002");
    }
    assert_eq!(shown(0, vec![part(xs(), 1, 3)]), "[2, 3]");
    assert_eq!(shown(0, vec![part(xs(), 3, 3)]), "[]");
    assert_eq!(shown(0, vec![part(text("hola"), 1, 3)]), r#""ol""#);
    for (from, to, want) in [(0, 1, "ñ"), (1, 3, "a😀"), (3, 3, ""), (2, 3, "😀"), (0, 3, "ña😀")] {
        assert_eq!(ok(0, vec![part(text("ña😀"), from, to)]), Value::str(want));
    }
    for (from, to) in [(1, 5), (-1, 2), (2, 1), (4, i64::MAX)] {
        assert_eq!(code(eval(0, vec![part(xs(), from, to)])), "R002");
        assert_eq!(code(eval(0, vec![part(text("ñ😀a"), from, to)])), "R002");
    }
}

#[test]
fn json_data() {
    let j = || lib("str.json", vec![text(r#"{"name":"x","size":[1,null]}"#)], Json);
    let part = |a: Expr, name: &str| e(ExprKind::JsonField(Box::new(a), name.into()), Json);
    assert_eq!(ok(0, vec![part(j(), "name")]), Value::str("x"));
    let error = eval(0, vec![part(j(), "sise")]).unwrap_err();
    assert_eq!(error.to_string(), r#"R003 no field "sise" in {name, size}"#);
    assert_eq!(code(eval(0, vec![part(part(j(), "size"), "x")])), "R003");
    assert_eq!(ok(0, vec![index(part(j(), "size"), int(1), Json)]), Value::Null);
    assert_eq!(code(eval(0, vec![index(j(), text("nope"), Json)])), "R002");
    assert_eq!(code(eval(0, vec![index(part(j(), "name"), int(0), Json)])), "R002");
    // A record inside of Json is a map, and an Option its value or null.
    let record = e(ExprKind::Record(vec![int(1), int(2)]), point());
    assert_eq!(shown(0, vec![to_json(list(vec![record]))]), r#"[{"x": 1, "y": 2}]"#);
    assert_eq!(ok(0, vec![to_json(none(Int))]), Value::Null);
    assert_eq!(shown(0, vec![to_json(nums(&[1]))]), "[1]");
    // j["a"]["b"] = 2 adds the key
    let start = lib("str.json", vec![text(r#"{"a":{}}"#)], Json);
    let main = vec![set(0, start), assign(0, vec![at(text("a")), at(text("b"))], None, to_json(int(2))), v(0, Json)];
    assert_eq!(shown(1, main), r#"{"a": {"b": 2}}"#);
}

#[test]
fn data_nested_without_end_is_refused() {
    let grow = |next: Expr| vec![set(0, to_json(int(1))), whilst(boolean(true), vec![assign(0, vec![], None, next)]), v(0, Json)];
    assert_eq!(code(eval(1, grow(to_json(list(vec![v(0, Json)]))))), "R004");
    let body = vec![
        set(1, to_json(map(Str, Json, vec![]))),
        change("json.set", 1, vec![], vec![text("a"), v(0, Json)], Unit),
        assign(0, vec![], None, v(1, Json)),
    ];
    assert_eq!(code(eval(2, vec![set(0, to_json(int(1))), whilst(boolean(true), body)])), "R004");
    // When the deep part is hidden behind others it is found at the end, and nothing overflows until then.
    let few = || to_json(nums(&[1]));
    let wide = to_json(list(vec![few(), v(0, Json), few(), few()]));
    let many = each(Pat::Any, range(int(0), int(200_000)), vec![assign(0, vec![], None, wide)]);
    assert_eq!(code(eval(1, vec![set(0, to_json(int(1))), many, v(0, Json)])), "R004");
}

#[test]
fn closures_copy_what_they_capture() {
    let f = |body: Expr| lambda(1, vec![0], 2, body);
    let ty = || Type::Fn(vec![Int], Box::new(Int));
    let call_it = |slot: u32, x: i64| e(ExprKind::CallValue(Box::new(v(slot, ty())), vec![int(x)]), Int);
    // let n = 1; let f = |x| x + n; n = 100; f(1)
    let main = vec![set(0, int(1)), set(1, f(bin(Add, i(0), i(1)))), assign(0, vec![], None, int(100)), call_it(1, 1)];
    assert_eq!(ok(2, main), Value::Int(2));
    let len = lib("list.len", vec![v(1, li())], Int);
    let main = vec![set(0, nums(&[1])), set(1, f(bin(Add, i(0), len))), push(0, int(2)), call_it(1, 0)];
    assert_eq!(ok(2, main), Value::Int(1));
    // A named function as a value
    let twice = func("twice", 1, 1, bin(Mul, i(0), int(2)));
    let main = vec![set(0, e(ExprKind::FuncRef(0), ty())), call_it(0, 21)];
    assert_eq!(eval_with(vec![twice.clone()], 1, main).unwrap(), Value::Int(42));
    let made = lib("list.map", vec![nums(&[1, 2]), e(ExprKind::FuncRef(0), ty())], li());
    assert_eq!(format!("{:?}", eval_with(vec![twice], 0, vec![made]).unwrap()), "[2, 4]");
}

#[test]
fn a_long_chain_of_closures_is_freed() {
    let ty = || Type::Fn(vec![], Box::new(Int));
    let call_it = e(ExprKind::CallValue(Box::new(v(0, ty())), vec![]), Int);
    let next = assign(0, vec![], None, lambda(0, vec![1], 1, call_it));
    let main =
        vec![set(0, lambda(0, vec![], 0, int(1))), each(Pat::Any, range(int(0), int(300_000)), vec![set(1, v(0, ty())), next]), int(5)];
    assert_eq!(ok(2, main), Value::Int(5));
}

#[test]
fn builtins_that_call_functions() {
    let xs = || nums(&[3, 1, 2]);
    let odd = || one(1, bin(Eq, bin(Rem, i(0), int(2)), int(1)));
    let two = || Type::Tuple(vec![li(), li()]);
    let failed = || attempt(iff(boolean(true), fail("no"), int(1)));
    for (name, args, ty, want) in [
        ("list.map", vec![xs(), one(1, bin(Mul, i(0), int(2)))], li(), "[6, 2, 4]"),
        ("list.par_map", vec![xs(), one(1, bin(Mul, i(0), int(2)))], li(), "[6, 2, 4]"),
        ("list.filter", vec![xs(), odd()], li(), "[3, 1]"),
        ("list.filter_map", vec![xs(), one(1, iff(bin(Gt, i(0), int(1)), some(i(0)), none(Int)))], li(), "[3, 2]"),
        ("list.flat_map", vec![xs(), one(1, ints(int(0), i(0)))], li(), "[0, 1, 2, 0, 0, 1]"),
        ("list.fold", vec![xs(), int(10), one(2, bin(Sub, i(0), i(1)))], Int, "4"),
        ("list.any", vec![xs(), one(1, bin(Gt, i(0), int(2)))], Bool, "true"),
        ("list.any", vec![empty(Int), odd()], Bool, "false"),
        ("list.all", vec![xs(), one(1, bin(Gt, i(0), int(1)))], Bool, "false"),
        ("list.all", vec![empty(Int), odd()], Bool, "true"),
        ("list.find", vec![xs(), one(1, bin(Lt, i(0), int(3)))], option_of(Int), "Some(1)"),
        ("list.find", vec![ints(int(5), int(9)), one(1, bin(Gt, i(0), int(6)))], option_of(Int), "Some(7)"),
        ("list.find", vec![xs(), one(1, bin(Gt, i(0), int(3)))], option_of(Int), "None"),
        ("list.position", vec![xs(), one(1, bin(Lt, i(0), int(3)))], option_of(Int), "Some(1)"),
        ("list.position", vec![ints(int(5), int(9)), one(1, bin(Gt, i(0), int(6)))], option_of(Int), "Some(2)"),
        ("list.count", vec![xs(), odd()], Int, "2"),
        ("list.sort_by", vec![xs(), one(1, neg(i(0)))], li(), "[3, 2, 1]"),
        ("list.sort_by", vec![ints(int(0), int(6)), one(1, bin(Rem, i(0), int(2)))], li(), "[0, 2, 4, 1, 3, 5]"),
        ("list.min_by", vec![xs(), one(1, neg(i(0)))], option_of(Int), "Some(3)"),
        ("list.max_by", vec![ints(int(0), int(6)), one(1, bin(Rem, i(0), int(2)))], option_of(Int), "Some(1)"),
        ("list.max_by", vec![empty(Int), one(1, i(0))], option_of(Int), "None"),
        ("list.group_by", vec![xs(), one(1, bin(Rem, i(0), int(2)))], map_of(Int, li()), "{1: [3, 1], 0: [2]}"),
        ("list.partition", vec![xs(), odd()], two(), "([3, 1], [2])"),
        ("option.map", vec![some(int(1)), one(1, bin(Add, i(0), int(1)))], option_of(Int), "Some(2)"),
        ("option.map", vec![none(Int), one(1, bin(Add, i(0), int(1)))], option_of(Int), "None"),
        ("option.and_then", vec![some(int(1)), one(1, none(Int))], option_of(Int), "None"),
        ("result.map", vec![attempt(int(1)), one(1, bin(Add, i(0), int(1)))], result_of(Int), "Ok(2)"),
        ("result.map", vec![failed(), one(1, i(0))], result_of(Int), r#"Err("no")"#),
    ] {
        assert_eq!(shown(0, vec![lib(name, args.clone(), ty.clone())]), want, "{name}");
        // The same with a function that is only known when it runs.
        let mut args = args;
        let Some(f) = args.pop() else { continue };
        args.push(v(0, f.ty.clone()));
        assert_eq!(shown(1, vec![set(0, f), lib(name, args, ty)]), want, "{name} with a value");
    }
}

#[test]
fn a_return_in_a_lambda_only_leaves_the_lambda() {
    let body = block(vec![when(bin(Eq, i(0), int(2)), give(int(0))), bin(Mul, i(0), int(10))]);
    assert_eq!(shown(0, vec![lib("list.map", vec![nums(&[1, 2, 3]), one(1, body)], li())]), "[10, 0, 30]");
    let test = |x: i64| block(vec![when(bin(Eq, i(0), int(x)), give(boolean(true))), boolean(false)]);
    assert_eq!(ok(0, vec![lib("list.any", vec![nums(&[1, 2]), one(1, test(2))], Bool)]), Value::Bool(true));
    assert_eq!(shown(0, vec![lib("list.filter", vec![nums(&[1, 2, 1]), one(1, test(1))], li())]), "[1, 1]");
    let maybe = iff(bin(Eq, i(0), int(1)), none(Int), some(i(0)));
    let inside = e(ExprKind::Propagate { value: Box::new(maybe), leaves: true }, Int);
    let body = one(1, some(bin(Add, inside, int(1))));
    assert_eq!(shown(0, vec![lib("list.filter_map", vec![nums(&[1, 2]), body], li())]), "[3]");
}

#[test]
fn folds_that_build_something() {
    let acc = |ty: Type| v(0, ty);
    let line = one(2, bin(Add, bin(Add, acc(Str), interp(vec![Part::Value(i(1), None)])), text(",")));
    assert_eq!(ok(0, vec![lib("list.fold", vec![nums(&[1, 2]), text(""), line], Str)]), Value::str("1,2,"));
    let twice = one(2, bin(Add, acc(Str), acc(Str)));
    assert_eq!(ok(0, vec![lib("list.fold", vec![nums(&[1, 2]), text("ab"), twice], Str)]), Value::str("abababab"));
    // |m, x| { let mut m = m; m.push(x); m }
    let body = block(vec![set(2, acc(li())), change("list.push", 2, vec![], vec![i(1)], Unit), v(2, li())]);
    // Copying the list each time would pass the time limit.
    for f in [lambda(2, vec![], 3, body), one(2, bin(Add, acc(li()), list(vec![i(1)])))] {
        let big = lib("list.fold", vec![ints(int(0), int(300_000)), empty(Int), f], li());
        assert_eq!(ok(0, vec![lib("list.len", vec![big], Int)]), Value::Int(300_000));
    }
}

#[test]
fn growing_does_not_copy() {
    let body = vec![
        add_to(0, interp(vec![Part::Value(i(3), None), Part::Text("\n".into())])),
        push(1, i(3)),
        change("map.insert", 2, vec![], vec![i(3), i(3)], Unit),
        add_to(1, list(vec![i(3)])),
        assign(1, vec![at(int(0))], None, i(3)),
        assign(2, vec![at(int(0))], Some(Add), int(1)),
    ];
    let main = vec![
        set(0, text("")),
        set(1, nums(&[0])),
        set(2, map(Int, Int, vec![(int(0), int(0))])),
        each(Pat::Bind(3), range(int(0), int(200_000)), body),
        tuple(vec![
            lib("str.len", vec![v(0, Str)], Int),
            lib("list.len", vec![v(1, li())], Int),
            lib("map.len", vec![v(2, map_of(Int, Int))], Int),
        ]),
    ];
    // With a copy of any of them each time it would pass the time limit.
    assert_eq!(shown(4, main), "(1288890, 400001, 200000)");
}

#[test]
fn a_text_that_grows_can_be_read_and_captured() {
    let s = || v(0, Str);
    let len = |x: Expr| lib("str.len", vec![x], Int);
    let f = || Type::Fn(vec![], Box::new(Str));
    let main = vec![
        set(0, text(&"x".repeat(300))),
        add_to(0, text("a")),
        set(1, s()),
        set(2, lambda(0, vec![0], 1, s())),
        add_to(0, s()),
        add_to(0, text("b")),
        assign(0, vec![], None, bin(Add, bin(Add, s(), text("c")), text("d"))),
        tuple(vec![
            len(v(1, Str)),
            len(e(ExprKind::CallValue(Box::new(v(2, f())), vec![]), Str)),
            len(s()),
            lib("str.ends_with", vec![s(), text("xabcd")], Bool),
        ]),
    ];
    assert_eq!(shown(3, main), "(301, 301, 605, true)");
}

#[test]
fn try_gives_the_error_and_takes_back_files() {
    let host = Memory::default();
    let write = |p: &str| lib("write", vec![text(p), text("")], Unit);
    let main = vec![write("a"), set(0, attempt(seq(vec![write("b"), fail("no")]))), attempt(seq(vec![write("c")])), v(0, result_of(Unit))];
    let value = run(&program(vec![], 1, main), &host, &Limits::default()).unwrap();
    assert_eq!(format!("{value:?}"), r#"Err("no")"#);
    assert_eq!(*host.writes.lock().unwrap(), ["a", "c"]);
    // One inside of the other, and an error several calls further in
    let next = call(0, vec![bin(Sub, i(0), int(1))], Int);
    let deep = func("deep", 1, 1, iff(bin(Eq, i(0), int(0)), fail("deep"), bin(Add, int(1), next)));
    let inner = attempt(call(0, vec![int(20)], Int));
    let main = vec![set(0, int(3)), attempt(tuple(vec![i(0), inner, bin(Div, i(0), int(1))]))];
    assert_eq!(format!("{:?}", eval_with(vec![deep], 1, main).unwrap()), r#"Ok((3, Err("deep"), 3))"#);
}

#[test]
fn option_and_result_leave_or_stop() {
    let ask = |value: Expr, leaves| e(ExprKind::Propagate { value: Box::new(value), leaves }, Int);
    let f = func("f", 1, 1, some(bin(Add, ask(v(0, option_of(Int)), true), int(1))));
    let main = vec![tuple(vec![call(0, vec![some(int(1))], option_of(Int)), call(0, vec![none(Int)], option_of(Int))])];
    assert_eq!(format!("{:?}", eval_with(vec![f], 0, main).unwrap()), "(Some(2), None)");
    let stop = ask(none(Int), false);
    let span = stop.span;
    let error = eval(0, vec![stop]).unwrap_err();
    assert_eq!((error.code, error.span), ("R008", Some(span)));
    let error = eval(0, vec![ask(attempt(iff(boolean(true), fail("why"), int(1))), false)]).unwrap_err();
    assert_eq!(error.to_string(), "R008 why");
}

#[test]
fn patterns() {
    let s = |variant, args| e(ExprKind::Variant(variant, args), shape());
    let area = |x: Expr| {
        let arms = vec![
            (Pat::Variant(0, vec![]), None, int(0)),
            (Pat::Variant(1, vec![Pat::Bind(1)]), Some(bin(Gt, i(1), int(100))), int(-1)),
            (Pat::Variant(1, vec![Pat::Bind(2)]), None, bin(Mul, i(2), i(2))),
            (Pat::Variant(2, vec![Pat::Literal(Value::Int(1)), Pat::Any]), None, int(1)),
            (Pat::Variant(2, vec![Pat::Bind(3), Pat::Bind(4)]), None, bin(Mul, i(3), i(4))),
        ];
        ok(5, vec![matching(x, arms)])
    };
    assert_eq!(area(s(0, vec![])), Value::Int(0));
    assert_eq!(area(s(1, vec![int(3)])), Value::Int(9));
    assert_eq!(area(s(1, vec![int(300)])), Value::Int(-1));
    assert_eq!(area(s(2, vec![int(1), int(8)])), Value::Int(1));
    assert_eq!(area(s(2, vec![int(2), int(8)])), Value::Int(16));

    for (x, want) in [(1, "some"), (4, "other"), (5, "some"), (7, "some"), (8, "other"), (1 << 40, "some"), (0, "low")] {
        let arms = vec![
            (Pat::Or(vec![Pat::Literal(Value::Int(1)), Pat::Range(5, 7), Pat::Literal(Value::Int(1 << 40))]), None, text("some")),
            (Pat::Range(i64::MIN, 0), None, text("low")),
            (Pat::Any, None, text("other")),
        ];
        assert_eq!(ok(0, vec![matching(int(x), arms)]), Value::str(want), "{x}");
    }

    // Nested, with texts and Option inside of a tuple and a record
    let arms = vec![
        (Pat::Tuple(vec![Pat::Literal(Value::str("b")), Pat::Any]), None, int(1)),
        (Pat::Tuple(vec![Pat::Any, Pat::Variant(0, vec![])]), None, int(2)),
        (Pat::Tuple(vec![Pat::Bind(0), Pat::Variant(1, vec![Pat::Bind(1)])]), None, i(1)),
    ];
    assert_eq!(ok(2, vec![matching(tuple(vec![text("a"), some(int(4))]), arms)]), Value::Int(4));
    let record = e(ExprKind::Record(vec![int(1), int(2)]), point());
    let arms =
        vec![(Pat::Record(vec![(1, Pat::Literal(Value::Int(3)))]), None, int(0)), (Pat::Record(vec![(1, Pat::Bind(0))]), None, i(0))];
    assert_eq!(ok(1, vec![matching(record, arms)]), Value::Int(2));
    let pat = Pat::Tuple(vec![Pat::Bind(1), Pat::Tuple(vec![Pat::Bind(0), Pat::Any])]);
    let main = vec![bind(pat, tuple(vec![int(1), tuple(vec![int(2), int(3)])])), bin(Sub, i(1), i(0))];
    assert_eq!(ok(2, main), Value::Int(-1));
}

#[test]
fn records_and_updates() {
    let p = || v(0, point());
    let fields = vec![(0, field(p(), 1, Int)), (1, field(p(), 0, Int))];
    let update = e(ExprKind::Update { base: Box::new(p()), fields }, point());
    // p = {..p, x: p.y, y: p.x}
    let main = vec![
        set(0, e(ExprKind::Record(vec![int(1), int(2)]), point())),
        set(1, p()),
        assign(0, vec![], None, update),
        list(vec![p(), v(1, point())]),
    ];
    assert_eq!(shown(2, main), "[P { x: 2, y: 1 }, P { x: 1, y: 2 }]");
}

#[test]
fn contracts() {
    let early = when(bin(Eq, i(0), int(7)), give(int(99)));
    let mut f = func("half", 1, 3, block(vec![early, bin(Div, i(0), int(2))]));
    f.requires = vec![bin(Ge, i(0), int(0)), bin(Ne, i(0), int(1))];
    f.ensures = vec![bin(Le, bin(Mul, i(2), int(2)), i(0))];
    f.result_slot = 2;
    let (first, after) = (f.requires[0].span, f.ensures[0].span);
    let half = |x: i64| eval_with(vec![f.clone()], 0, vec![call(0, vec![int(x)], Int)]);
    assert_eq!(half(9).unwrap(), Value::Int(4));
    let error = half(-5).unwrap_err();
    assert_eq!((error.code, error.span), ("R006", Some(first)));
    assert_eq!(error.msg, "requires 1 of half does not hold: left is -5, right is 0");
    assert_eq!(half(1).unwrap_err().code, "R006");
    let error = half(7).unwrap_err();
    assert_eq!((error.code, error.span), ("R007", Some(after)));
    assert_eq!(error.msg, "ensures of half does not hold: left is 198, right is 7");
}

#[test]
fn asserts_show_both_sides() {
    let bad = bin(Eq, nums(&[1]), nums(&[2]));
    let span = bad.span;
    let error = eval(0, vec![check(bad, None)]).unwrap_err();
    assert_eq!((error.code, error.span), ("R005", Some(span)));
    assert_eq!(error.msg, "assert the condition: left is [1], right is [2]");
    let error = eval(0, vec![check(not(boolean(true)), Some(text("why")))]).unwrap_err();
    assert_eq!(error.msg, "why (assert the condition)");
    assert_eq!(ok(0, vec![check(bin(Lt, int(1), int(2)), Some(fail("never"))), int(1)]), Value::Int(1));
    // A long side is cut.
    let long = lib("str.repeat", vec![text("é"), int(100_000)], Str);
    assert!(eval(0, vec![check(bin(Eq, long, text("")), None)]).unwrap_err().msg.len() < 300);

    let mut p = program(vec![], 0, vec![unit()]);
    p.tests = [true, false].map(|good| (good.to_string(), func("", 0, 0, check(boolean(good), None)))).to_vec();
    let test = |i| run_test(&p, i, &Memory::default(), &Limits::default()).map_err(|e| e.code);
    assert_eq!([test(0), test(1), test(2)], [Ok(()), Err("R005"), Err("R002")]);
}

#[test]
fn texts() {
    let parts = vec![
        Part::Text("a".into()),
        Part::Value(int(-120), None),
        Part::Value(int(i64::MIN), None),
        Part::Value(int(7), Some("03".into())),
        Part::Value(text("é"), None),
        Part::Value(some(int(1)), None),
    ];
    assert_eq!(ok(0, vec![interp(parts)]), Value::str("a-120-9223372036854775808007é1"));
    let sum = bin(Add, bin(Add, text("a"), v(0, Str)), bin(Add, text("c"), v(0, Str)));
    assert_eq!(ok(1, vec![set(0, text("b")), sum]), Value::str("abcb"));
    let sum = bin(Add, bin(Add, nums(&[1]), nums(&[2])), bin(Add, nums(&[]), nums(&[3])));
    assert_eq!(shown(0, vec![sum]), "[1, 2, 3]");
}

#[test]
fn print_and_fail() {
    let host = Memory::default();
    let fails = fail("stop");
    let span = fails.span;
    let main = vec![lib("print", vec![text("a")], Unit), lib("print", vec![nums(&[1, 2])], Unit), fails];
    let error = run(&program(vec![], 0, main), &host, &Limits::default()).unwrap_err();
    assert_eq!((error.to_string(), error.span), ("R008 stop".into(), Some(span)));
    assert_eq!(*host.printed.lock().unwrap(), ["a", "[1,2]"]);
}

#[test]
fn limits_stop_the_program() {
    let with = |limits: Limits, funcs: Vec<Func>, slots, main| run(&program(funcs, slots, main), &Memory::default(), &limits);
    // try does not catch it.
    let forever = attempt(seq(vec![whilst(boolean(true), vec![])]));
    let start = Instant::now();
    let error = with(Limits { seconds: Some(1), ..Limits::default() }, vec![], 0, vec![forever]).unwrap_err();
    assert_eq!(error.to_string(), "R009 it took more than 1 s");
    // Or when somebody else says so
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let other = stop.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        other.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    let forever = whilst(boolean(true), vec![]);
    let error = with(Limits { stop: Some(stop), ..Limits::default() }, vec![], 0, vec![forever]).unwrap_err();
    assert_eq!(error.to_string(), "R009 stopped");
    assert!(start.elapsed().as_secs() < 20);

    let endless = func("f", 1, 1, call(0, vec![bin(Add, i(0), int(1))], Int));
    let error = with(Limits::default(), vec![endless], 0, vec![call(0, vec![int(0)], Int)]).unwrap_err();
    assert_eq!(error.to_string(), "R009 more than 1000 calls inside of each other");
    let down = func("f", 1, 1, iff(bin(Eq, i(0), int(0)), int(0), call(0, vec![bin(Sub, i(0), int(1))], Int)));
    let go = |limits: Limits, n: i64| with(limits, vec![down.clone()], 0, vec![call(0, vec![int(n)], Int)]);
    assert_eq!(go(Limits::default(), 999).unwrap(), Value::Int(0));
    assert_eq!(code(go(Limits::default(), 1000)), "R009");
    assert_eq!(go(Limits { depth: 2_000_000, ..Limits::default() }, 1_000_000).unwrap(), Value::Int(0));

    let small = || Limits { items: 100, bytes: 1000, ..Limits::default() };
    let forever = |setup: Expr, step: Expr| vec![setup, whilst(boolean(true), vec![step])];
    let programs = [
        forever(set(0, empty(Int)), push(0, int(1))),
        forever(set(0, nums(&[1])), add_to(0, v(0, li()))),
        forever(set(0, nums(&[1])), change("list.extend", 0, vec![], vec![v(0, li())], Unit)),
        forever(set(0, text("a")), add_to(0, text("b"))),
        forever(set(0, text("a")), assign(0, vec![], None, interp(vec![Part::Value(v(0, Str), None), Part::Text("x".into())]))),
        vec![ints(int(0), int(101))],
        vec![ints(int(i64::MIN), int(i64::MAX))],
        vec![lib("str.repeat", vec![text("ab"), int(501)], Str)],
        vec![lib("list.map", vec![ints(int(0), int(101)), one(1, i(0))], li())],
    ];
    for main in programs {
        assert_eq!(code(with(small(), vec![], 1, main)), "R009");
    }
}

#[test]
fn par_map_keeps_order_and_gives_the_first_error() {
    let work = |n: i64| {
        // Later items are done sooner.
        let spin = each(Pat::Any, range(int(0), bin(Mul, bin(Sub, int(n), i(0)), int(20))), vec![add_to(1, int(1))]);
        let bad = when(bin(Eq, bin(Rem, i(0), int(300)), int(299)), seq(vec![bin(Div, i(0), int(0))]));
        lambda(1, vec![], 2, block(vec![set(1, int(0)), spin, bad, i(0)]))
    };
    let par = |to: i64| vec![lib("list.par_map", vec![ints(int(0), int(to)), work(to)], li())];
    assert_eq!(ok(0, par(299)), Value::list((0..299).map(Value::Int).collect()));
    let error = eval(0, par(1500)).unwrap_err();
    assert_eq!(error.to_string(), "R001 299 / 0: division by zero");
    assert!(error.span.is_some());
    assert_eq!(shown(0, par(0)), "[]");
}

#[test]
fn par_map_uses_threads_and_nests() {
    let host = Memory::default();
    let slow = one(1, lib("exists", vec![text("x")], Bool));
    let main = vec![lib("list.par_map", vec![ints(int(0), int(8)), slow], list_of(Bool))];
    run(&program(vec![], 0, main), &host, &Limits::default()).unwrap();
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    assert!(threads < 2 || host.most.load(Ordering::SeqCst) > 1);

    // f(n) = [n - 1].par_map(f), as deep as calls may go
    let ty = Type::Fn(vec![Int], Box::new(Int));
    let again = lib("list.par_map", vec![list(vec![bin(Sub, i(0), int(1))]), e(ExprKind::FuncRef(0), ty)], li());
    let f = func("f", 1, 1, iff(bin(Eq, i(0), int(0)), int(5), index(again, int(0), Int)));
    assert_eq!(eval_with(vec![f.clone()], 0, vec![call(0, vec![int(900)], Int)]).unwrap(), Value::Int(5));
    assert_eq!(code(eval_with(vec![f], 0, vec![call(0, vec![int(1100)], Int)])), "R009");

    // The time limit counts inside too.
    let forever = one(1, block(vec![whilst(boolean(true), vec![]), i(0)]));
    let limits = Limits { seconds: Some(1), ..Limits::default() };
    let main = vec![lib("list.par_map", vec![ints(int(0), int(50)), forever], li())];
    let start = Instant::now();
    assert_eq!(code(run(&program(vec![], 0, main), &host, &limits)), "R009");
    assert!(start.elapsed().as_secs() < 20);
}

#[test]
fn par_map_that_takes_back_files_runs_alone() {
    // Each item writes two files, and every second one fails between them, inside of a try.
    let name = |k: i64| interp(vec![Part::Value(i(0), None), Part::Text("-".into()), Part::Value(int(k), None)]);
    let write = |k: i64| lib("write", vec![name(k), text("")], Unit);
    let odd = when(bin(Eq, bin(Rem, i(0), int(2)), int(1)), fail("odd"));
    let body = attempt(seq(vec![write(1), odd, write(2)]));
    let host = Memory::default();
    let main = vec![lib("list.par_map", vec![ints(int(0), int(200)), one(1, body)], list_of(result_of(Unit)))];
    run(&program(vec![], 0, main), &host, &Limits::default()).unwrap();
    let want: Vec<String> = (0..200).step_by(2).flat_map(|i| [format!("{i}-1"), format!("{i}-2")]).collect();
    assert_eq!(*host.writes.lock().unwrap(), want);
}

#[test]
fn the_place_of_an_error_is_the_expression() {
    let bad = index(nums(&[1]), int(5), Int);
    let span = bad.span;
    let f = func("f", 1, 1, bin(Add, i(0), bad));
    let error = eval_with(vec![f], 0, vec![call(0, vec![int(1)], Int)]).unwrap_err();
    assert_eq!(error.span, Some(span));
    // An error of a builtin and of the host
    for bad in [lib("str.int", vec![text("x")], Int), lib("read", vec![text("x")], Str)] {
        let span = bad.span;
        assert_eq!(eval(0, vec![bad]).unwrap_err().span, Some(span));
    }
}

#[test]
fn big_literals_and_wrong_programs() {
    let many: Vec<Expr> = (0..1000).map(|k| bin(Add, i(0), int(k))).collect();
    let sum = lib("list.fold", vec![list(many), int(0), one(2, bin(Add, i(0), i(1)))], Int);
    assert_eq!(ok(1, vec![set(0, int(1)), sum]), Value::Int(500_500));
    // A mistake of the checker is an error and not a crash.
    assert_eq!(code(eval(1, vec![bin(Add, i(0), int(1))])), "R009");
    assert_eq!(code(eval(1, vec![set(0, text("x")), bin(Add, i(0), i(0))])), "R009");
    assert_eq!(code(eval(100_000, vec![int(1)])), "R009");
    assert_eq!(code(eval(0, vec![call(5, vec![], Int)])), "R009");
}

/// A host that wants a program to stop after it was asked a few times.
struct Impatient(Memory, AtomicUsize);

impl Host for Impatient {
    fn call(&self, name: &str, args: &[Value], types: &[Type]) -> Result<Value, Error> {
        self.0.call(name, args, types)
    }
    fn foreign(&self, function: &Extern, args: &mut [Value]) -> Result<Value, Error> {
        self.0.foreign(function, args)
    }
    fn declare(&self, needs: &[Need]) -> Result<(), Error> {
        self.0.declare(needs)
    }
    fn savepoint(&self) -> usize {
        self.0.savepoint()
    }
    fn rollback(&self, savepoint: usize) -> Result<(), Error> {
        self.0.rollback(savepoint)
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        self.0.commit()
    }
    fn print(&self, line: &str) {
        self.0.print(line)
    }
    fn going(&self) -> Result<(), Error> {
        match self.1.fetch_add(1, Ordering::SeqCst) < 3 {
            true => Ok(()),
            false => Err(Error::new("R009", "stopped")),
        }
    }
}

#[test]
fn without_a_limit_of_time_the_host_can_still_end_it() {
    let limits = Limits { seconds: None, ..Limits::default() };
    let forever = || whilst(boolean(true), vec![]);
    let inside = lib("list.par_map", vec![ints(int(0), int(50)), one(1, block(vec![forever(), i(0)]))], li());
    for main in [attempt(seq(vec![forever()])), inside] {
        let host = Impatient(Memory::default(), AtomicUsize::new(0));
        assert_eq!(run(&program(vec![], 0, vec![main]), &host, &limits).unwrap_err().to_string(), "R009 stopped");
    }
    // Far away is no overflow.
    let limits = Limits { seconds: Some(u64::MAX), ..Limits::default() };
    assert_eq!(run(&program(vec![], 0, vec![int(1)]), &Memory::default(), &limits).unwrap(), Value::Int(1));
}

#[test]
fn par_map_cannot_save() {
    let save = || lib("save", vec![], Unit);
    let body = one(1, block(vec![save(), i(0)]));
    let main = vec![lib("list.par_map", vec![nums(&[1, 2]), body], li())];
    assert_eq!(code(run(&program(vec![], 0, main), &Memory::default(), &Limits::default())), "R011");
}
