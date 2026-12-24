//! Functions with type parameters: what is accepted, what a body needs of a T, and what a call has to fulfil.
mod common;
use common::{parse, value};

#[track_caller]
fn is(source: &str, out: &str) {
    assert_eq!(value(source), out, "{source}");
}

#[track_caller]
fn has(source: &str, parts: &[&str]) {
    let Err(d) = tanda_check::check(&parse(source), source) else { panic!("accepted:\n{source}") };
    let e: Vec<String> = d.iter().map(|d| d.render(source)).collect();
    let e = e.join("\n");
    for part in parts {
        assert!(e.contains(part), "{e:?} lacks {part:?}\n{source}");
    }
}

#[test]
fn types_come_from_the_call() {
    let first = "fn first<T>(xs: [T]) -> Option<T> { xs.get(0) }\n";
    is(&format!("{first}(first([1]), first([\"ñ\"]), first::<Int>([]))"), "(Some(1), Some(\"ñ\"), None)");
    is(&format!("{first}let x: Option<Float> = first([]); x"), "None");
    is(&format!("{first}let x: Option<Float> = first([1]); x"), "Some(1.0)");
    is(&format!("{first}[[1], [2, 3], []].map(first)"), "[Some(1), Some(2), None]");
    is(&format!("{first}[[1], [2]].map(|xs| first(xs))"), "[Some(1), Some(2)]");
    is(&format!("{first}first([[1]])?.first().or(0) + first(0..3).or(0)"), "1");
    is(&format!("{first}let f = first; f([true])"), "Some(true)");
    is(&format!("{first}[4].first()"), "Some(4)");
    is("fn id<T>(x: T) -> T { x }\n(id(id(1)), id(()), id(|x: Int| x + 1)(2), [1].id())", "(1, (), 3, [1])");
    is(
        "fn pair<A, B>(a: A, b: B) -> (B, A) { (b, a) }\nfn twice<T>(x: T) -> ((T, T), T) { (pair(x, x), x) }\ntwice(\"a\")",
        "((\"a\", \"a\"), \"a\")",
    );
    is("fn apply<T, U, F: Fn(T) -> U>(x: T, f: F) -> U { f(x) }\n(apply(1, |x| x + 1), apply(\"ab\", |s| s.len()), apply::<Int, Str, _>(1, |x| str(x)))", "(2, 2, \"1\")");
    is("fn later<F, T>(f: F, x: T) -> T where F: Fn(T) -> T, T: Clone { f(x) }\nlater(|x| x * 2, 4)", "8");
    is("fn grid<T>(w: Int, h: Int, x: T) -> [[T]] { (0..h).map(|_| (0..w).map(|_| x)) }\ngrid(2, 1, \"é\")", "[[\"é\", \"é\"]]");
    is("struct P { n: Int }\nimpl P { fn with<T>(self, f: fn(Int) -> T) -> T { f(self.n) } fn of<T>(x: T, n: Int) -> (P, T) { (P { n }, x) } }\n(P { n: 2 }.with(|n| [n]), P::of(\"a\", 3).0.n, P::of::<Float>(1, 3).1)", "([2], 3, 1.0)");
    has(&format!("{first}first([])"), &["C024 2:1", "the type T of first cannot be found out", "first::<Int>(...)"]);
    has(&format!("{first}first([None])"), &["C024", "T of first"]);
    has(&format!("{first}first::<Int, Str>([1])"), &["C022", "first takes 1 type, found 2"]);
    has(&format!("{first}first::<Int>([\"a\"])"), &["C023", "expected Int, found Str"]);
    has("fn f(x: Int) -> Int { x }\nf::<Int>(1)", &["C022", "f takes no types"]);
    has("fn pair<T>(a: T, b: T) -> [T] { [a, b] }\npair(1, \"a\")", &["C023 2:6", "expected Str, found Int"]);
}

#[test]
fn places_and_contracts() {
    is(
        "fn trade<T>(a: &mut T, b: &mut T) { let t = a; a = b; b = t; }\nlet mut p = ([1], [2, 3]); trade(&mut p.0, &mut p.1); p",
        "([2, 3], [1])",
    );
    is("fn change<T>(xs: &mut [T], f: fn(T) -> T) { for x in xs { x = f(x); } }\nlet mut xs = [\"a\", \"b\"]; change(&mut xs, |x| x + \"!\"); xs", "[\"a!\", \"b!\"]");
    is("fn last<T>(xs: [T]) -> T requires xs.len() > 0 ensures [result] == xs[xs.len() - 1..] { xs[-1] }\nlast([1, 2])", "2");
    is("fn put<K, V>(m: &mut {K: V}, k: K, v: V) -> Option<V> { let old = m.get(k); m[k] = v; old }\nlet mut m = {\"é\": 1}; (put(&mut m, \"é\", 2), put(&mut m, \"b\", 3), m)", "(Some(1), None, {\"é\": 2, \"b\": 3})");
    has("fn set<T>(a: &mut T, b: T) { a = b; }\nlet mut x = 1; set(&mut x, 2.5);", &["C023"]);
}

#[test]
fn habits_from_rust() {
    is("fn a<'a, 'b: 'a, T: Clone + std::fmt::Debug + 'static>(x: &'a [T], y: &'b str) -> &'a T where T: PartialOrd { &x[0] }\na([3], \"x\")", "3");
    is("fn a<T>(x: T) -> T where T: Copy + Add<Output = T> + Mul<T, Output = T>, { x * x + x }\n(a(3), a(0.5))", "(12, 0.75)");
    is("fn a<T: ?Sized + Default,>(x: Box<T>) -> Box<T> { x.clone() }\na(1)", "1");
    is("fn a<F: for<'a> FnMut(&'a Int) -> Int + Send>(f: F) -> Int { f(1) }\na(|x| x + 1)", "2");
    is("let x = 'b'; let c = x <'c'; let d = ['a', 'b']; (c, d)", "(true, [\"a\", \"b\"])");
    is("fn count<K: Hash + Eq>(ks: Vec<K>) -> HashMap<K, i32> { let mut m: {K: Int} = HashMap::new(); for k in ks { m[k] = m.get(k).or(0) + 1; } m }\ncount([(1, \"a\"), (1, \"a\")])", "{(1, \"a\"): 2}");
}

#[test]
fn what_a_body_needs() {
    let largest =
        "struct Enemy { hp: Int }\nfn largest<T>(xs: [T]) -> T {\n  let mut a = xs[0];\n  for b in xs { if a < b { a = b; } }\n  a\n}\n";
    is(&format!("{largest}(largest([1, 3, 2]), largest([[\"a\"], [\"ñ\"]]), largest([(1, 2.5), (1, 0.5)]))"), "(3, [\"ñ\"], (1, 2.5))");
    has(
        &format!("{largest}largest([Enemy {{ hp: 1 }}]).hp"),
        &["C023 7:1", "largest needs an order for T, because of `a < b` in line 4, and Enemy has none"],
    );
    has(&format!("{largest}[[Some(1)]].map(largest)"), &["C023 7:17", "largest needs an order for T", "Option<Int> has none"]);
    // The function in between needs it too.
    let far = format!("{largest}fn best<A>(x: A, y: A) -> A {{ largest([x, y]) }}\n");
    is(&format!("{far}best(1.5, 2)"), "2.0");
    has(
        &format!("{far}best(None, Some(1))"),
        &["C023 8:1", "best needs an order for A, because of `largest([x, y])` in line 7, and Option<Int> has none"],
    );
    // Through functions that call each other
    has("fn a<T>(x: T, n: Int) -> Bool { if n == 0 { false } else { b(x, n - 1) } }\nfn b<U>(x: U, n: Int) -> Bool { if x == x { a(x, n) } else { true } }\na(|x: Int| x, 1)", &["C023 3:1", "a needs a T that can be compared", "`b(x, n - 1)` in line 1", "functions are never equal"]);
    has(
        "fn sum<T>(a: T, b: T) -> T { a + b }\nsum(\"a\", \"b\")",
        &["C023 2:1", "sum needs a number for T, because of `a + b` in line 1, and Str is none"],
    );
    has("fn neg<T>(a: T) -> T { -a }\nneg([1])", &["needs a number for T", "`-a`", "[Int] is none"]);
    has("fn sum<T>(a: [T]) -> T { a.sum() }\nsum([\"a\"])", &["needs a number for T", "`a.sum()`"]);
    has("fn m<T>(x: T) -> {T: Int} { {x: 1} }\nm(1)", &["C023"]);
    has("fn m<T>(k: T) -> {T: Int} { [(k, 1)].to_map() }\nm([1])", &["C023 2:1", "m needs a key of a map for T", "[Int] cannot be one"]);
    has("fn j<T>(x: T) -> Json { {a: [x]} }\nj(\"a\".bytes())", &["j needs a T that fits in JSON", "Bytes does not"]);
    is("fn j<T>(x: T) -> Json { {a: [x]} }\n(j(1), j(j(Some(1))))", "({\"a\": [1]}, {\"a\": [{\"a\": [1]}]})");
    is("fn r<T>(s: Str) -> [T] { s.json() }\nlet x: [Int] = r(\"[1]\"); (x, r::<Str>(\"[\\\"a\\\"]\"))", "([1], [\"a\"])");
    has("fn r<T>(s: Str) -> T { s.json() }\nr::<Range>(\"1\")", &["r needs a T that can be read from text", "Range cannot"]);
    has("fn s<T>(x: T) -> Str { f\"{x}\" }\ns(|x: Int| x)", &["s needs a T that can be shown as text", "fn(Int) -> Int cannot"]);
    is("fn s<T>(x: T) -> Str { f\"{x:.1}\" }\n(s(1.25), s(2))", "(\"1.2\", \"2.0\")");
    has("fn s<T>(x: T) -> Str { f\"{x:.1}\" }\ns([1])", &["s needs a T that goes with {:.1}"]);
    // Nobody calls it: nothing to fulfil, and mistakes in it are found all the same.
    is("fn f<T>(a: T) -> Bool { a < a }\n1", "1");
    has("fn f<T>(a: T) -> Int { a }\n1", &["C023 1:24", "expected Int, found T"]);
    has("fn f<T>(a: T) -> T { a + 1 }\n1", &["C023", "+ does not work on T and Int", "another T"]);
    has("fn f<T>(a: T) -> T { 0 }\n1", &["C023", "expected T, found Int"]);
    has("fn f<T, U>(a: T) -> U { a }\n1", &["C023", "expected U, found T"]);
}

#[test]
fn what_a_t_does_not_have() {
    has("fn f<T>(x: T) -> Int { x.len() }\n1", &["C021 1:26", "a T has no methods", "len: fn(T)"]);
    has("fn f<T>(x: T) -> Int { x.hp }\n1", &["C020", "T has no field \"hp\"", "hp: fn(T)"]);
    has("fn f<T>() -> T { T::new() }\n1", &["C021", "a T has no functions", "new: fn() -> T"]);
    has("fn f<T: Default>() -> T { T::default() }\n1", &["C021", "a T has no functions"]);
    is("struct P { n: Int }\nimpl P { fn draw(self) -> Str { f\"P{self.n}\" } }\nfn show<T>(xs: [T], draw: fn(T) -> Str) -> Str { xs.map(draw).join(\" \") }\nshow([P { n: 1 }, P { n: 2 }], P::draw)", "\"P1 P2\"");
    is("fn text(x: Int) -> Str { str(x) }\nfn f<T>(x: T) -> T { let y = x.clone(); y }\nf(1).text()", "\"1\"");
    has("struct T { a: Int }\nfn f<T>(x: T) { }\n1", &["C011 2:6", "T is a type: take another name"]);
    has("fn f<T, T>(x: T) { }\n1", &["C011 1:9", "T is there twice"]);
    has("fn f<T>(x: T) { }\nfn g(x: T) { }\n1", &["C010 2:9", "no type \"T\""]);
    has("fn f<T>(x: T<Int>) { }\n1", &["C0"]);
}

#[test]
fn copies_have_an_end() {
    is("fn f<T>(x: T, n: Int) -> Int { if n == 0 { 0 } else { f(x, n - 1) + g(x, n - 1) } }\nfn g<T>(x: T, n: Int) -> Int { if n == 0 { 1 } else { f(x, n - 1) } }\nf(1, 5) + f(\"a\", 5)", "10");
    has(
        "fn f<T>(x: T, n: Int) -> Int { if n == 0 { 0 } else { f([x], n - 1) } }\nf(1, 3)",
        &["C025 1:55", "f calls itself with a larger type each time", "Int, then [Int], then [[Int]]"],
    );
    has("fn f<T>(x: T, n: Int) -> Int { if n == 0 { 0 } else { f((x, x), n - 1) } }\nf(1, 3)", &["C025"]);
    has(
        "fn f<A, B>(a: A, b: B, n: Int) -> Int { if n == 0 { 0 } else { f([a], b, n - 1) + f(a, [b], n - 1) } }\nf(1, 1, 3)",
        &["C025", "the copies of functions with type parameters are too many, or their types too large: f is there"],
    );
    // Few expressions, with types that double in each line
    let lines: String = (0..9).map(|i| format!("let b{} = (b{i}, b{i}); ", i + 1)).collect();
    let wide = vec!["1"; 250].join(", ");
    has(
        &format!("fn a<T>(x: T) {{ let b0 = x; {lines} }}\na(({wide})); a([({wide})]); a(Some(({wide})));"),
        &["C025 2:", "a is there 3 times"],
    );
}

#[test]
fn there_is_one_copy_for_each_set_of_types() {
    let names = |source: &str| {
        let program = tanda_check::check(&parse(source), source).unwrap_or_else(|d| panic!("{}", d[0].render(source)));
        program.funcs.iter().map(|f| f.name.clone()).collect::<Vec<_>>()
    };
    let first = "fn a() -> Int { 1 }\nfn first<T>(xs: [T]) -> T { xs[0] }\nfn b() -> Int { first([a()]) }\n";
    // Those without type parameters are always there, also when nobody calls them.
    assert_eq!(names(&format!("{first}1")).iter().filter(|n| *n == "first").count(), 1);
    assert_eq!(names(&format!("{first}(first([1]), first([2]), first([\"a\"]), b())")).iter().filter(|n| *n == "first").count(), 2);
    assert_eq!(names("fn first<T>(xs: [T]) -> T { xs[0] }\n1"), [] as [String; 0]);
    assert_eq!(names("fn a() { }\nfn b() { a(); }\n1"), ["a", "b"]);
    // Lifetimes and the type of a function make no copies.
    assert_eq!(names("fn f<'a, F: Fn(Int) -> Int>(g: F) -> Int { g(1) }\nf(|x| x) + f(|x| x + 1)"), ["f"]);
}

#[test]
fn hostile_and_odd() {
    // The caller's own letters do not mix with those of the function
    is(
        "fn a<T, U>(x: T, y: U) -> (T, U) { let r = b(y, x); (r.1, r.0) }\nfn b<T, U>(x: T, y: U) -> (T, U) { (x, y) }\na(1, \"é\")",
        "(1, \"é\")",
    );
    is("fn a<T>(x: T) -> [T] { let f = |y: T| [x, y]; f(x) }\na(1) == a(1)", "true");
    is("fn a<T>(x: T) -> T { let y: T = x; let ys: [T] = []; ys.get(0).or(y) }\na((1, \"é\"))", "(1, \"é\")");
    is("fn a<T>(x: Option<T>, y: T) -> T { match x { Some(z) => z, None => y } }\n(a(None, 1), a(Some(\"b\"), \"c\"))", "(1, \"b\")");
    is(
        "fn a<T, E>(x: Result<T, E>) -> Option<T> { if let Ok(v) = x { Some(v) } else { None } }\nlet r: Result<Int, Str> = Ok(4); a(r)",
        "Some(4)",
    );
    is("fn a<T>(x: T, n: Float) -> Float { n }\na(1, 2)", "2.0");
    is("fn a<T>(x: T, y: T) -> [T] { [x, y] }\n(a(1.5, 2), a(1, 2))", "([1.5, 2.0], [1, 2])");
    is("fn a<T>(xs: [T]) -> [[T]] { xs.chunks(2).map(|c| c.rev()) }\na([1, 2, 3])", "[[2, 1], [3]]");
    is("fn a<T>(xs: [T]) -> [T] { xs.sort().unique() }\na([3, 1, 3])", "[1, 3]");
    has("fn a<T>(xs: [T]) -> [T] { xs.sort() }\na([|x: Int| x])", &["a needs an order for T"]);
    is("fn a<T>(x: T) -> T { x }\ntest \"t\" { assert a(1) == 1; }\nconst N: Int = 3;\na(N)", "3");
    is("struct Box2 { of: [Int] }\nfn a<T>(x: T) -> T { x }\na(Box2 { of: a([1]) }).of", "[1]");
}

/// The type of a place cannot bend, so it decides before the values, and a bare `2` comes last.
#[test]
fn places_decide_before_numbers() {
    let all = "fn push_twice<T>(xs: &mut [T], x: T) { xs.push(x); xs.push(x); }\nfn g<T>(x: T, xs: &mut [T]) { xs.push(x); }\n\
        fn h<T>(x: T, xs: [T]) -> [T] { [x] + xs }\nfn two<T>(x: T, y: T) -> [T] { [x, y] }\n\
        fn each<T, U>(x: T, xs: &mut [U], f: fn(T, U) -> U) { for y in xs { y = f(x, y); } }\nstruct S { a: [Float] }\n";
    for (rest, out) in [
        ("let mut b = [1.5]; push_twice(&mut b, 2); b", "[1.5, 2.0, 2.0]"),
        ("let mut b = [1.5]; push_twice(&mut b, -2); b", "[1.5, -2.0, -2.0]"),
        ("let mut b: [Float] = []; push_twice(&mut b, 2); b", "[2.0, 2.0]"),
        ("let mut b = []; push_twice(&mut b, 2); b", "[2, 2]"),
        ("let mut s = S { a: [] }; push_twice(&mut s.a, 2); s.a.push_twice(3); s.a", "[2.0, 2.0, 3.0, 3.0]"),
        ("let mut m = {\"a\": [0.5]}; push_twice(&mut m[\"a\"], 2); m", "{\"a\": [0.5, 2.0, 2.0]}"),
        ("let mut b = [1.5]; g(2, &mut b); b", "[1.5, 2.0]"),
        ("let mut b = [1.5]; 2.g(&mut b); b", "[1.5, 2.0]"),
        ("let mut b = [1.5]; let n = 2; g(n, &mut b); b", "[1.5, 2.0]"),
        ("let mut b = [None]; g(Some(-2), &mut b); b", "[None, Some(-2)]"),
        ("let b = [1.5]; (h(2, b), 2.h(b), h((-2), b), h(2, []), h(2, [1]))", "([2.0, 1.5], [2.0, 1.5], [-2.0, 1.5], [2], [2, 1])"),
        ("(two(1, 2.5), two(2.5, 1), two(1, 2), 1.two(2.5))", "([1.0, 2.5], [2.5, 1.0], [1, 2], [1.0, 2.5])"),
        ("let r: [Float] = two(1, 2); let j: Json = two(1, 2); (r, j)", "([1.0, 2.0], [1, 2])"),
        ("let mut b = [1.5]; each(2, &mut b, |x, y| y * x); b", "[3.0]"),
        // What runs keeps its order.
        ("let mut b = [[1.5], [2.5]]; let mut n = [0]; g({ n.push(1); 7 }, &mut b[n.len() - 1]); b", "[[1.5], [2.5, 7.0]]"),
        ("let mut b = [[1.5], [2.5]]; let mut n = [0]; push_twice(&mut b[n.len() - 1], { n.push(1); 7 }); b", "[[1.5, 7.0, 7.0], [2.5]]"),
    ] {
        is(&format!("{all}{rest}"), out);
    }
    has(&format!("{all}let mut b = [1.5]; push_twice(&mut b, \"a\");"), &["C023 7:39", "expected Float, found Str"]);
    has(&format!("{all}let mut b = [1]; push_twice(&mut b, 2.5);"), &["C023 7:37", "expected Int, found Float"]);
    has(&format!("{all}let mut b = [1.5]; push_twice(b, 2);"), &["C030 7:31", "write &mut b fix: &mut"]);
    has(&format!("{all}let b = [1.5]; g(2, &mut b);"), &["C030", "let mut b"]);
    has(&format!("{all}g(2, &mut [1.5]);"), &["C030", "this is only a value"]);
    let mut wrong = 0;
    for source in ["let mut b = [1.5]; push_twice(b, 2);", "g(2, &mut [1.5]);", "g(2, &mut c);", "let b = [1.5]; b.push_twice(2);"] {
        let source = format!("{all}{source}");
        let Err(d) = tanda_check::check(&parse(&source), &source) else { panic!("accepted: {source}") };
        wrong += usize::from(d.len() != 1);
    }
    assert_eq!(wrong, 0, "one mistake is one message");
}

#[test]
fn a_wrong_type_is_told_once() {
    let source = "fn top<T>(xs: [T]) -> T { xs.sort()[0] }\nprint(top([|x: Int| x]))";
    let Err(d) = tanda_check::check(&parse(source), source) else { panic!("accepted") };
    assert_eq!(d.len(), 1, "{d:?}");
    has(source, &["C023 2:7", "top needs an order for T"]);
}

#[test]
fn a_type_has_a_largest_size() {
    let lines = |n: usize, line: &dyn Fn(usize) -> String| (0..n).map(line).collect::<Vec<_>>().join("\n");
    // Each line has a type with twice the parts of the one before: 2,047 in line 11.
    is(&format!("let b0 = 1;\n{}\nb9.0.0.0.0.0.0.0.0.0", lines(9, &|i| format!("let b{} = (b{i}, b{i});", i + 1))), "1");
    let told = "this type has more than 2,000 parts: declare a struct";
    has(&format!("let b0 = 1;\n{}", lines(40, &|i| format!("let b{} = (b{i}, b{i});", i + 1))), &["C023 11:11", told]);
    has(&format!("let b0 = 1;\n{}", lines(40, &|i| format!("let b{} = {{a: b{i}, é: b{i}}};", i + 1)).replace('é', "b")), &["C023", told]);
    has(&format!("let b0 = 1;\n{}", lines(40, &|i| format!("let b{} = [b{i}].zip([b{i}]);", i + 1))), &["C023", told]);
    has(
        &format!(
            "let b0 = || 1;\n{}",
            lines(40, &|i| format!("let b{} = |x| {{ if x {{ (b{i}, b{i}) }} else {{ (b{i}, b{i}) }} }};", i + 1))
        ),
        &["C023", told],
    );
    has(
        &format!("let b0 = 1;\n{}", lines(40, &|i| format!("let b{} = match (b{i}, b{i}) {{ (x, y) => (y, x) }};", i + 1))),
        &["C023", told],
    );
    // Types that are open at first, and grow behind the place where they stand
    has(&format!("let b0 = |x| 1;\n{}", lines(40, &|i| format!("let b{} = |x| b{i}((x, x));", i + 1))), &["C023", told]);
    // A struct counts as one, and a wide record of a person is far from the end.
    is(&format!("struct B0 {{ v: Int }}\n{}\n1", lines(12, &|i| format!("struct B{} {{ a: B{i}, b: B{i} }}", i + 1))), "1");
    let wide = lines(600, &|i| format!("k{i}: {{en: \"a\", es: \"é\"}},"));
    is(&format!("let t = {{{wide}}};\nt.k599.es"), "\"é\"");
    has(
        &format!("fn f<T>(x: T) -> T {{ x }}\nf({{{}}})", lines(300, &|i| format!("k{i}: 1,"))),
        &["C025", "a T of f has more than 256 parts here"],
    );
    // Many expressions with a large type
    has(&format!("let t = {{{wide}}};\n{}", "t;".repeat(4000)), &["C023", "more than 5,000,000 parts together"]);
}
