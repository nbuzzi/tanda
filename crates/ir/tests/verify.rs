//! The verifier: it accepts what is right, and each rule has a module that breaks it.
use tanda_ir::*;

#[test]
fn the_forms_are_right() {
    verify(&parse(include_str!("forms.ir")).unwrap()).unwrap();
}

/// A module that is right, with more in it than the functions below need
const HEAD: &str = "layout l0 8 { ptr? @0 }\nblock k0 text\nblock k1 list l0\nblock k2 box l0\nstatic s0 text k0 \"a\"
func f1 \"g\" (int, ptr) -> (int, float) {\nb0(v0: int, v1: ptr):\n  release v1\n  v2 = float 0x0\n  ret v0, v2\n}
func f2 \"code\" (ptr, int) -> (int) {\nb0(v0: ptr, v1: int):\n  ret v1\n}\n";

/// The first function gets this as its blocks. It has an int, a bool, a float and a ptr, and gives a status.
fn error(body: &str) -> String {
    let f = format!("func f0 \"f\" (int, bool, float, ptr) -> (int) {{\nb0(v0: int, v1: bool, v2: float, v3: ptr):\n{body}\n}}\n");
    let text = HEAD.replacen("func f1", &format!("{f}func f1"), 1);
    match verify(&parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"))) {
        Ok(()) => "ok".into(),
        Err(e) => e,
    }
}

#[test]
fn each_rule_of_functions() {
    for (body, want) in [
        ("  ret v0", "ok"),
        // Kinds
        ("  v4 = add v0, v2\n  ret v4", "f0 \"f\" b0, `v4 = add v0, v2`: operands: v2 is float and has to be int"),
        ("  v4 = feq v0, v2\n  ret v0", "v0 is int and has to be float"),
        ("  v4 = eq v0, v1\n  ret v0", "v1 is bool and has to be int"),
        ("  v4 = eq v2, v2\n  ret v0", "floats are compared with `feq` and `fne`"),
        ("  v4 = eq v3, v3\n  v5 = ne v1, v1\n  ret v0", "ok"),
        ("  v4 = lt v3, v3\n  ret v0", "v3 is ptr and has to be int"),
        ("  v4 = not v0\n  ret v0", "v0 is int and has to be bool"),
        ("  v4 = select v1, v0, v2\n  ret v0", "v2 is float and has to be int"),
        ("  v4: float = add v0, v0\n  ret v0", "results: v4 is float and has to be int"),
        ("  v4, v5: int = add v0, v0\n  ret v0", "results: 2 values, and 1 are wanted"),
        ("  add v0, v0\n  ret v0", "results: 0 values, and 1 are wanted"),
        ("  v4 = load.int v0\n  ret v0", "v0 is int and has to be addr"),
        ("  store.int v3 + 16, v2\n  ret v0", "v2 is float and has to be int"),
        ("  v4 = item v3, v2, 8\n  ret v0", "v2 is float and has to be int"),
        ("  v4 = context\n  retain v4\n  ret v0", "v4 is addr and has to be ptr"),
        ("  release v0\n  ret v0", "v0 is int and has to be ptr"),
        ("  br v0, b1, b1\nb1:\n  ret v0", "v0 is int and has to be bool"),
        ("  switch v1 { else: b1 }\nb1:\n  ret v0", "v1 is bool and has to be int"),
        ("  switch v0 { 1: b1, 2: b1, 1: b1, else: b1 }\nb1:\n  ret v0", "1 is there twice"),
        // Constants
        ("  v4 = step 0\n  ret v0", "the number of steps is 1 to 2147483647"),
        ("  v4 = step 2147483648\n  ret v0", "the number of steps is 1 to 2147483647"),
        ("  v4 = static s1\n  ret v0", "there is no such constant"),
        ("  v4 = func f3\n  ret v0", "there is no such function"),
        ("  v4 = func f1\n  ret v0", "has the block of the function, a ptr, as its first parameter"),
        ("  v4 = int 1\n  v5 = rt block_new(v4)\n  ret v0", "k1 is no block that `block_new` makes"),
        ("  v4 = int -1\n  v5 = rt list_new(v4, v4)\n  ret v0", "k-1 is no block that `list_new` makes"),
        ("  v4 = int 2\n  v5 = rt block_new(v4)\n  ret v0", "ok"),
        // Calls
        ("  v4, v5 = call f1(v0, v3)\n  ret v4", "ok"),
        ("  v4, v5 = call f1(v0)\n  ret v4", "arguments: 1 values, and 2 are wanted"),
        ("  v4, v5 = call f1(v3, v0)\n  ret v4", "arguments: v3 is ptr and has to be int"),
        ("  v4 = call f1(v0, v3)\n  ret v4", "results: 1 values, and 2 are wanted"),
        ("  call f9()\n  ret v0", "there is no such function"),
        ("  v4 = func f2\n  v5 = callptr v4(v3, v0) -> (int)\n  ret v5", "ok"),
        ("  v4 = func f2\n  v5 = callptr v4(v0) -> (int)\n  ret v5", "the first argument has to be the block of the function"),
        ("  v4 = func f2\n  v5 = callptr v4() -> (int)\n  ret v5", "the first argument has to be the block of the function"),
        ("  v4 = func f2\n  v5 = callptr v4(v3) -> (ptr)\n  ret v0", "the first result has to be the status"),
        ("  v4 = callptr v0(v3) -> (int)\n  ret v0", "v0 is int and has to be addr"),
        ("  v4 = rt too_deep()\n  ret v0", "arguments: 0 values, and 1 are wanted"),
        ("  v4 = rt too_deep(v0, v0)\n  ret v0", "arguments: 2 values, and 1 are wanted"),
        ("  v4, v5 = rt equal(v0)\n  ret v0", "arguments: 1 values, and at least 2 are wanted"),
        ("  v4, v5 = rt equal(v0, v0, v2, v1, v3)\n  ret v0", "ok"),
        ("  v4 = context\n  v5, v6 = rt equal(v0, v0, v4)\n  ret v0", "v4 is an addr, which is no part of a value"),
        ("  v4 = rt call(v0, v0) -> (ptr)\n  ret v0", "results: v4 is ptr and has to be int"),
        ("  v4, v5 = rt call(v0, v0) -> (int, addr)\n  ret v0", "v5 is an addr"),
        ("  v4, v5 = rt change(v0, v0, v0, v3) -> (int, ptr)\n  ret v0", "how many components the place has is a constant"),
        ("  v4 = int 2\n  v5, v6 = rt change(v0, v0, v4, v3) -> (int, ptr)\n  ret v0", "the place has 2 components, and they are not both"),
        ("  v4 = int 1\n  v5, v6 = rt change(v0, v0, v4, v3) -> (int, int)\n  ret v0", "the place has 1 components, and they are not both"),
        ("  v4 = int 1\n  v5, v6, v7 = rt change(v0, v0, v4, v3, v0) -> (int, ptr, float)\n  ret v0", "ok"),
        // Ends
        ("  ret", "`ret`: results: 0 values, and 1 are wanted"),
        ("  ret v2", "`ret v2`: results: v2 is float and has to be int"),
        ("  jump b1\nb1(v4: int):\n  ret v4", "`jump b1`: values for b1: 0 values, and 1 are wanted"),
        ("  br v1, b1(v0), b1(v2)\nb1(v4: int):\n  ret v4", "values for b1: v2 is float and has to be int"),
        ("  jump b7", "b0 goes to b7, which is not there"),
        ("  jump b1\nb1:\n  jump b0(v0, v1, v2, v3)", "b1 goes back to b0"),
        // Made before it is used
        ("  v4 = add v5, v0\n  v5 = int 1\n  ret v4", "v5 is made only later"),
        ("  v4 = add v0, v4\n  ret v4", "v4 is made only later"),
        ("  jump b1(v4)\nb1(v4: int):\n  ret v4", "v4 is made in b1, which not every way to b0 goes through"),
        (
            "  br v1, b1, b2\nb1:\n  v4 = int 1\n  jump b3\nb2:\n  jump b3\nb3:\n  ret v4",
            "b3, `ret v4`: v4 is made in b1, which not every way to b3",
        ),
        ("  br v1, b1, b2\nb1:\n  v4 = int 1\n  jump b2\nb2:\n  ret v0", "ok"),
        ("  ret v0\nb1:\n  v4 = int 1\n  trap\nb2:\n  ret v4", "ok"),
        ("  ret v99", "v99 is made nowhere"),
        ("  v4 = item v3, v0, 8\n  jump b1\nb1:\n  v5 = load.int v4\n  ret v5", "the address v4 is used outside of b0"),
        ("  v4 = context\n  jump b1\nb1:\n  v5 = load.int v4\n  ret v5", "ok"),
        // Depth
        ("  v4 = enter\n  leave\n  ret v0", "ok"),
        ("  v4 = enter\n  ret v0", "b0: returns, and 1 `enter` have no `leave`"),
        ("  leave\n  v4 = enter\n  ret v0", "b0: `leave` without `enter`"),
        (
            "  v4 = enter\n  br v4, b1, b2\nb1:\n  leave\n  jump b2\nb2:\n  leave\n  ret v0",
            "b2: 0 `enter` are open coming from b1, and 1 coming from b0",
        ),
        ("  jump b1\nb1:\n  v4 = enter\n  jump b1", "b1: 1 `enter` are open coming from b1, and 0 coming from b0"),
        ("  v4 = enter\n  trap", "ok"),
    ] {
        let found = error(body);
        assert!(if want == "ok" { found == "ok" } else { found.contains(want) }, "{body}\ngives  {found}\nwanted {want}");
    }
}

/// What the text form does not let through
#[test]
fn data_that_no_text_gives() {
    let good = parse(include_str!("forms.ir")).unwrap();
    let wrong = |change: &dyn Fn(&mut Module), want: &str| {
        let mut module = good.clone();
        change(&mut module);
        let error = verify(&module).expect_err(want);
        assert!(error.contains(want), "{error}\nwanted {want}");
    };
    wrong(&|m| m.funcs[0].blocks[1].params.push(3), "b1 makes v3, which is made already");
    wrong(&|m| m.funcs[0].blocks[1].params.push(300), "b1 makes v300, which has no kind");
    wrong(&|m| m.funcs[0].blocks.clear(), "f0 \"whole numbers\" has no blocks");
    wrong(&|m| m.funcs[0].params[1] = Kind::Bool, "the parameters of b0 are not those of the function");
    wrong(&|m| m.funcs[0].results[0] = Kind::Bool, "the first result has to be the status");
    wrong(&|m| m.funcs[3].blocks[0].insts[3].op = Op::Rt(999, vec![1]), "the runtime has no such function");
}

#[test]
fn declarations() {
    for (text, want) in [
        ("layout l0 12 { ptr @0 tag @8 }", "layout l0: the part @0 does not stand at a multiple of its size 8, or the layout has none"),
        ("layout l0 16 { int @4 }", "layout l0: the part @4 does not stand"),
        ("layout l0 16 { tag @4 tag @4 }", "layout l0: the part @4 is inside of the one before"),
        ("layout l0 8 { int @8 }", "layout l0: the parts need 16 bytes"),
        ("layout l0 8 { int? @0 }", "layout l0: only a ptr may be null"),
        ("layout l0 8 { addr @0 }", "layout l0: an address of code is no part of a value"),
        ("block k0 box l0", "block k0: there is no layout l0"),
        ("block k0 value\nstatic s0 text k0 \"\"", "static s0: k0 is not the block of a text"),
        ("site 0 0 0 f0", "site 0: f0 from 0 to 0 is no place"),
        ("export f0", "export: there is no f0"),
        ("export f0, f0\nfunc f0 \"\" () -> (int) {\nb0:\n  trap\n}", "export: f0 is there twice"),
    ] {
        let error = verify(&parse(text).unwrap()).expect_err(text);
        assert!(error.starts_with(want), "{text}\ngives  {error}\nwanted {want}");
    }
    verify(&Module::default()).unwrap();
}

/// Dominance against its definition: `a` dominates `b` when nobody gets to `b` without `a`.
#[test]
fn dominance_of_random_graphs() {
    let mut seed = 7u64;
    let mut random = |below: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % below
    };
    for _ in 0..2000 {
        let count = 1 + random(9);
        let to = |b: usize| To { block: b as u32, args: vec![] };
        let blocks: Vec<Code> = (0..count)
            .map(|_| {
                let end = match random(4) {
                    0 => End::Trap,
                    1 => End::Jump(to(random(count))),
                    2 => End::Branch(0, to(random(count)), to(random(count))),
                    _ => End::Switch(0, vec![(1, to(random(count))), (2, to(random(count)))], to(random(count))),
                };
                Code { params: vec![], insts: vec![], end, cold: false }
            })
            .collect();
        let reach = |without: usize| {
            let mut seen = vec![false; count];
            let mut open = if without == 0 { vec![] } else { vec![0] };
            while let Some(b) = open.pop() {
                if b != without && !std::mem::replace(&mut seen[b], true) {
                    open.extend(blocks[b].end.to_blocks().iter().map(|b| *b as usize));
                }
            }
            seen
        };
        let func = Func { blocks: blocks.clone(), ..Default::default() };
        let flow = flow::Flow::new(&func);
        let all = reach(usize::MAX);
        for a in 0..count {
            let without = reach(a);
            assert_eq!(flow.reached(a as u32), all[a]);
            for b in 0..count {
                let want = all[a] && all[b] && (a == b || !without[b]);
                assert_eq!(
                    flow.dominates(a as u32, b as u32),
                    want,
                    "b{a} b{b} {}",
                    print(&Module { funcs: vec![func.clone()], ..Default::default() })
                );
            }
        }
        assert_eq!(flow.order.len(), all.iter().filter(|x| **x).count());
    }
}
