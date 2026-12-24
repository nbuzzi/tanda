//! Counts of references: what is right passes, and each kind of mistake is found at its place.
use tanda_ir::*;

const PROGRAMS: [(&str, &str); 7] = [
    ("fib", include_str!("fib.ir")),
    ("loop", include_str!("loop.ir")),
    ("floats", include_str!("floats.ir")),
    ("list", include_str!("list.ir")),
    ("switch", include_str!("switch.ir")),
    ("many", include_str!("many.ir")),
    ("closure", include_str!("closure.ir")),
];

#[test]
fn programs_are_right() {
    for (name, text) in PROGRAMS {
        verify_ownership(&parse(text).unwrap()).unwrap_or_else(|e| panic!("{name}:\n{e}"));
    }
}

#[test]
fn random_modules_are_right() {
    let modules = std::env::var("MODULES").ok().and_then(|n| n.parse().ok()).unwrap_or(400);
    for seed in 0..modules {
        let module = random::module(seed, 3 + seed as usize % 40).module;
        verify_ownership(&module).unwrap_or_else(|e| panic!("seed {seed}:\n{e}\n{}", print(&module)));
    }
}

/// Changes one operation about references. Whatever a run then finds, the verifier has to have found before.
#[cfg(target_arch = "x86_64")]
#[test]
fn what_a_run_finds_is_found_before() {
    let modules = std::env::var("MODULES").ok().and_then(|n| n.parse().ok()).unwrap_or(120);
    let (mut found, mut both, mut right) = (0, 0, 0);
    for seed in 0..modules {
        let made = random::module(seed + 5000, 3 + seed as usize % 30);
        let mut random = random::Random(seed);
        for _ in 0..6 {
            let mut module = made.module.clone();
            let Some(what) = damage(&mut module, &mut random) else { continue };
            if verify(&module).is_err() {
                continue;
            }
            let before = verify_ownership(&module);
            let runs = made.args.iter().any(|args| {
                let run = interp::Run::new(&module, fake::table()).unwrap();
                let mut fake = fake::Fake::new(&module, 1_000_000);
                unsafe { run.call(fake.context(), 0, args) }.is_err() || fake.live() > 0
            });
            found += before.is_err() as usize;
            both += runs as usize;
            right += (before.is_ok() && !runs) as usize;
            if runs && before.is_ok() {
                panic!("seed {seed}, {what}: a run finds what the verifier does not\n{}", print(&module));
            }
        }
    }
    assert!(both * 3 > modules as usize && found >= both, "{found} found, {both} of them by a run too, {right} seem right");
    println!("{found} found, {both} of them by a run too, {right} seem right");
}

#[cfg(target_arch = "x86_64")]
fn damage(module: &mut Module, random: &mut random::Random) -> Option<String> {
    let mut places = vec![];
    for (f, func) in module.funcs.iter().enumerate() {
        for (b, block) in func.blocks.iter().enumerate() {
            for (i, inst) in block.insts.iter().enumerate() {
                if matches!(inst.op, Op::Retain(_) | Op::Release(_)) {
                    places.push((f, b, i));
                }
            }
        }
    }
    if places.is_empty() {
        return None;
    }
    let (f, b, i) = places[random.below(places.len())];
    let func = &mut module.funcs[f];
    let insts = &mut func.blocks[b].insts;
    let (Op::Retain(v) | Op::Release(v)) = insts[i].op else { return None };
    let what = match random.below(4) {
        0 => {
            insts.remove(i);
            "without"
        }
        1 => {
            let again = insts[i].clone();
            insts.insert(i, again);
            "twice"
        }
        2 => {
            insts[i].op = if matches!(insts[i].op, Op::Retain(_)) { Op::Release(v) } else { Op::Retain(v) };
            "turned"
        }
        _ => {
            // Another pointer in place of this one
            let all: Vec<Val> = (0..func.kinds.len() as Val).filter(|x| *x != v && func.kinds[*x as usize] == Kind::Ptr).collect();
            let other = *all.get(random.below(all.len()))?;
            insts[i].op = if matches!(insts[i].op, Op::Retain(_)) { Op::Retain(other) } else { Op::Release(other) };
            "another one in"
        }
    };
    Some(format!("f{f} b{b} {what} operation {i} of v{v}"))
}

/// A function that gets a text, a list of texts, a box with a text that may be null, and a bool. `|` stands for a new line.
fn check(body: &str) -> String {
    let body = body.split('|').map(|l| format!("  {}\n", l.trim())).collect::<String>();
    let text = format!(
        "layout l0 8 {{ ptr @0 }}\nlayout l1 16 {{ ptr? @0 int @8 }}
block k0 text\nblock k1 list l0\nblock k2 box l1\nblock k3 func l0\nblock k4 map l0 l0\nstatic s0 text k0 \"a\"\nexport f0, f1, f3
func f0 \"f\" (ptr, ptr, ptr, bool) -> (int, ptr) {{\nb0(v0: ptr, v1: ptr, v2: ptr, v3: bool):
  v4 = int 0\n  v5 = int 1\n  v6 = null\n{body}}}
func f1 \"same\" (ptr) -> (int, ptr) {{\nb0(v0: ptr):\n  v1 = int 0\n  ret v1, v0\n}}
func f2 \"code\" (ptr, ptr) -> (int, ptr) {{\nb0(v0: ptr, v1: ptr):\n  release v1\n  v2 = load.ptr v0 + 24\n  retain v2\n  v3 = int 0\n  ret v3, v2\n}}
func f3 \"takes the code\" () -> (int, addr) {{\nb0:\n  v0 = int 0\n  v1 = func f2\n  ret v0, v1\n}}\n"
    );
    let module = parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    verify(&module).unwrap_or_else(|e| panic!("{e}\n{text}"));
    verify_ownership(&module).map_or_else(|e| e, |_| "ok".into())
}

/// What `lower` and passes write when they are right
#[test]
fn sensible_code_passes() {
    for (what, body) in [
        ("everything is released", "release v0 | release v1 | release v2 | ret v4, v6"),
        ("one is given back", "release v1 | release v2 | ret v4, v0"),
        ("null and constants have no count", "v7 = static s0 | retain v7 | release v7 | release v7 | release v6 | release v0 | release v1 | release v2 | ret v4, v7"),
        ("a text of a list is read, and kept", "v7 = load.ptr v1 + 32 | v8 = load.int v7 + 16 | retain v7 | release v1 | release v0 | release v2 | ret v4, v7"),
        ("the older one of two loads", "v7 = rt list_own(v1) | v8 = load.ptr v7 + 32 | v9 = load.ptr v7 + 32 | retain v9 | release v9 | store.ptr v7 + 32, v0 | release v8 | release v2 | ret v4, v7"),
        ("an item gets another text", "v7 = rt list_own(v1) | v8 = item v7, v4, 8 + 32 | v9 = load.ptr v8 | store.ptr v8, v0 | release v9 | release v2 | ret v4, v7"),
        ("the same address, written in two ways", "v7 = rt list_own(v1) | v8 = item v7, v5, 8 + 32 | v9 = load.ptr v8 | store.ptr v7 + 40, v0 | release v9 | release v2 | ret v4, v7"),
        ("two items trade places", "v7 = rt list_own(v1) | v8 = item v7, v4, 8 + 32 | v9 = load.int v7 + 16 | v10 = item v7, v9, 8 + 24 | v11 = load.ptr v8 | v12 = load.ptr v10 | store.ptr v8, v12 | store.ptr v10, v11 | release v0 | release v2 | ret v4, v7"),
        ("taken out, made longer, put back", "v7 = rt block_own(v2) | v8 = load.ptr v7 + 16 | store.ptr v7 + 16, v6 | v9, v10 = rt text_add(v8, v0, v4) | v11 = ne v9, v4 | br v11, b1, b2 |b1: | release v0 | release v1 | release v7 | ret v5, v6 |b2: | store.ptr v7 + 16, v10 | release v0 | release v1 | ret v4, v7"),
        ("taken out in one block and put back in another", "v7 = rt block_own(v2) | v8 = load.ptr v7 + 16 | br v3, b1, b2 |b1: | v9 = load.ptr v7 + 16 | jump b2 |b2: | store.ptr v7 + 16, v0 | release v8 | release v1 | ret v4, v7"),
        ("a box in our hands lives on in a list", "v7 = rt list_own(v1) | store.ptr v7 + 32, v0 | v8 = load.int v0 + 16 | release v2 | ret v4, v7"),
        ("a list inside of a box is changed in its place", "v7 = rt block_own(v2) | v8 = rt list_own(v1) | store.ptr v7 + 16, v8 | store.ptr v8 + 32, v0 | ret v4, v7"),
        ("read from what keeps it, or from where it was", "retain v0 | v7 = rt block_own(v2) | store.ptr v7 + 16, v0 | v8, v9 = call f1(v7) | v10 = load.int v0 + 16 | release v9 | release v0 | release v1 | ret v8, v6"),
        ("a text of a list is lent to a box that goes", "v7 = load.ptr v1 + 32 | retain v7 | v8 = rt block_own(v2) | store.ptr v8 + 16, v7 | release v8 | v9 = load.int v7 + 16 | release v1 | release v0 | ret v4, v6"),
        ("null on one way", "v7 = load.ptr v2 + 16 | retain v7 | v8 = eq v7, v6 | br v8, b1, b2 |b1: | release v0 | jump b3(v6) |b2: | release v7 | jump b3(v0) |b3(v9: ptr): | release v1 | release v2 | ret v4, v9"),
        ("null after a status of 1", "release v1 | release v2 | v7, v8 = call f1(v0) | v9 = eq v7, v4 | v10 = not v9 | br v10, b1, b2 |b1: | ret v5, v6 |b2: | release v8 | ret v4, v6"),
        ("the same with a switch", "release v1 | release v2 | v7, v8 = call f1(v0) | switch v7 { 0: b2, else: b1 } |b1: | ret v5, v6 |b2: | release v8 | ret v4, v6"),
        ("the result of a call goes on", "release v1 | release v2 | v7, v8 = call f1(v0) | ret v7, v8"),
        ("a way that cannot be", "br v3, b1, b2 |b1: | trap |b2: | release v0 | release v1 | release v2 | ret v4, v6"),
        ("a variable that is replaced in a loop", "jump b1(v0, v4) |b1(v7: ptr, v8: int): | v9 = lt v8, v5 | br v9, b2, b3 |b2: | v10 = static s0 | v11, v12 = rt text_add(v7, v10, v4) | v13 = add v8, v5 | jump b1(v12, v13) |b3: | release v1 | release v2 | ret v4, v7"),
        ("a list and what is borrowed from it go around a loop", "v7 = load.ptr v1 + 32 | jump b1(v1, v7) |b1(v8: ptr, v9: ptr): | v10 = load.int v9 + 16 | br v3, b2, b3 |b2: | v11 = load.ptr v8 + 40 | jump b1(v8, v11) |b3: | release v8 | release v0 | release v2 | ret v4, v6"),
        ("a change that keeps the place on both ways", "v7, v8, v9 = rt change(v4, v4, v5, v1, v0) -> (int, ptr, ptr) | v10 = ne v7, v4 | br v10, b1, b2 |b1: | release v0 | release v2 | release v8 | ret v5, v6 |b2: | release v0 | release v2 | release v8 | ret v4, v9"),
        ("a key goes into a map, and a value is read there", "v7 = int 4 | v8 = rt map_new(v7, v4) | v9, v10 = rt map_put_text(v8, v0, v5, v4) | v11 = ne v9, v4 | br v11, b1, b2 |b1: | release v8 | release v0 | release v1 | release v2 | ret v5, v6 |b2: | release v0 | v12, v13 = rt map_text(v8, v1) | br v12, b3, b4 |b3: | v14 = load.ptr v13 + 0 | retain v14 | release v8 | release v1 | release v2 | ret v4, v14 |b4: | release v8 | release v1 | release v2 | ret v4, v6"),
        ("the entries of a map", "v7 = load.addr v2 + 32 | v8 = item v7, v4, 16 + 8 | v9 = load.ptr v8 + 0 | retain v9 | release v2 | release v0 | release v1 | ret v4, v9"),
        ("a function value lends its block", "v7 = int 3 | v8 = rt block_new(v7) | v9 = func f2 | store.addr v8 + 16, v9 | store.ptr v8 + 24, v0 | v10, v11 = callptr v9(v8, v1) -> (int, ptr) | release v8 | release v2 | ret v10, v11"),
        ("the code is called by its name", "v7 = int 3 | v8 = rt block_new(v7) | v9 = func f2 | store.addr v8 + 16, v9 | store.ptr v8 + 24, v0 | v10, v11 = call f2(v8, v1) | release v8 | release v2 | ret v10, v11"),
        ("one of two is borrowed", "v7 = select v3, v0, v6 | v8 = load.int v0 + 16 | retain v7 | release v0 | release v7 | release v1 | release v2 | ret v4, v6"),
        ("the code looks at the count itself", "v7 = load.int v1 + 0 | v8 = eq v7, v5 | br v8, b1(v1), b2 |b1(v9: ptr): | store.int v9 + 16, v4 | jump b3(v9) |b2: | v10 = rt list_own(v1) | jump b3(v10) |b3(v11: ptr): | release v0 | release v2 | ret v4, v11"),
        ("room and count at once", "v7 = load.int v1 + 0 | v8 = eq v7, v5 | v9 = bool 0 | v10 = select v3, v8, v9 | br v10, b1(v1), b2 |b1(v11: ptr): | store.int v11 + 16, v4 | release v0 | release v2 | ret v4, v11 |b2: | v12, v13 = rt list_room(v1, v5, v4) | v14 = eq v12, v4 | br v14, b1(v13), b3 |b3: | release v0 | release v2 | ret v5, v6"),
        ("null, or not wanted", "v7 = bool 1 | v8 = eq v0, v6 | v9 = select v3, v7, v8 | br v9, b1, b2 |b1: | release v0 | jump b3 |b2: | release v0 | jump b3 |b3: | release v1 | release v2 | ret v4, v6"),
        ("a text of an item, changed where it stands", "v7 = rt block_own(v2) | v8 = load.ptr v7 + 16 | v9 = load.int v8 + 0 | v10 = eq v9, v5 | br v10, b1(v8), b2 |b1(v11: ptr): | store.int v11 + 16, v4 | release v0 | release v1 | ret v4, v7 |b2: | v12 = rt list_own(v8) | store.ptr v7 + 16, v12 | jump b1(v12)"),
        ("the last item is taken away", "v7 = rt list_own(v1) | v8 = load.int v7 + 16 | v9 = sub v8, v5 | v10 = item v7, v9, 8 + 32 | v11 = load.ptr v10 | store.int v7 + 16, v9 | release v7 | release v0 | release v2 | ret v4, v11"),
        ("owned for a whole loop", "v7 = rt list_own(v1) | jump b1(v7, v4) |b1(v8: ptr, v9: int): | v10 = lt v9, v5 | br v10, b2, b3 |b2: | store.int v8 + 16, v9 | v11 = add v9, v5 | jump b1(v8, v11) |b3: | release v0 | release v2 | ret v4, v8"),
    ] {
        let found = check(body);
        assert!(found == "ok", "{what}: {found}");
    }
}

#[test]
fn mistakes_are_said_where_they_are() {
    for (what, body, want) in [
        ("a value of a map is read after the map", "v7, v8 = rt map_text(v2, v0) | v9 = load.ptr v8 + 0 | release v2 | retain v9 | release v0 | release v1 | ret v4, v9", "`retain v9`: v9 may be freed already"),
        ("never released", "release v0 | release v1 | ret v4, v6", "f0 \"f\" b0, `ret v4, v6`: v2 still has 1 reference, and nobody releases it (a parameter of b0; nothing takes its reference)"),
        ("released twice", "release v0 | release v0 | release v1 | release v2 | ret v4, v6", "b0, `release v0`: v0 has no reference to give away (a parameter of b0; taken by `release v0` in b0"),
        ("released and given back", "release v0 | release v1 | release v2 | ret v4, v0", "`ret v4, v0`: v0 has no reference to give away"),
        ("read after the end", "release v0 | v7 = load.int v0 + 16 | release v1 | release v2 | ret v4, v6", "`v7 = load.int v0 + 16`: v0 may be freed already"),
        ("borrowed and given back", "v7 = load.ptr v1 + 32 | release v1 | release v0 | release v2 | ret v4, v7", "`ret v4, v7`: v7 has no reference to give away (made by `v7 = load.ptr v1 + 32` in b0"),
        ("retained too late", "v7 = load.ptr v1 + 32 | release v1 | retain v7 | release v0 | release v2 | ret v4, v7", "`retain v7`: v7 may be freed already"),
        ("released on one way", "br v3, b1, b2 |b1: | release v0 | jump b2 |b2: | release v1 | release v2 | ret v4, v6", "b2: v0 has 1 reference coming from b0, and no reference coming from b1"),
        ("lost on the way", "release v1 | release v2 | br v3, b1, b2 |b1: | v7 = rt show(v4) | jump b2 |b2: | ret v4, v0", "b1, `jump b2`: v7 still has 1 reference on the way to b2, where nobody knows it"),
        ("one more in each turn", "release v1 | release v2 | jump b1 |b1: | retain v0 | br v3, b1, b2 |b2: | ret v4, v0", "b1: v0 has 1 reference coming from b0, and 2 references coming from b1"),
        ("one less in each turn", "release v1 | release v2 | jump b1 |b1: | release v0 | br v3, b1, b2 |b2: | ret v4, v6", "b1: v0 has 1 reference coming from b0, and no reference coming from b1"),
        ("a loop that gives away what it needs again", "release v1 | release v2 | jump b1(v0) |b1(v7: ptr): | v8, v9 = call f1(v7) | release v9 | br v3, b1(v7), b2 |b2: | ret v4, v6", "b1: v7 has 1 reference coming from b0, and no reference coming from b1"),
        ("given to two", "v7, v8 = call f1(v0) | v9, v10 = call f1(v0) | release v1 | release v2 | release v8 | ret v9, v10", "`v9, v10 = call f1(v0)`: v0 has no reference to give away"),
        ("added to itself", "v7, v8 = rt text_add(v0, v0, v4) | release v1 | release v2 | ret v7, v8", "`v7, v8 = rt text_add(v0, v0, v4)`: v0 may be freed already"),
        ("lost by writing over it", "v7 = rt list_own(v1) | v8 = load.ptr v7 + 32 | store.ptr v7 + 32, v0 | release v2 | ret v4, v7", "`ret v4, v7`: v8 still has 1 reference"),
        ("written twice", "v7 = int 2 | v8 = rt block_new(v7) | store.ptr v8 + 16, v0 | store.ptr v8 + 16, v1 | release v2 | ret v4, v8", "`ret v4, v8`: v0 still has 1 reference"),
        ("stored in two places", "v7 = rt list_own(v1) | store.ptr v7 + 32, v0 | store.ptr v7 + 40, v0 | release v2 | ret v4, v7", "`store.ptr v7 + 40, v0`: v0 has no reference to give away, and the place that has it still does afterwards"),
        ("taken by the runtime while its place still has it", "v7 = rt block_own(v2) | v8 = load.ptr v7 + 16 | v9, v10 = rt text_add(v8, v0, v4) | store.ptr v7 + 16, v10 | release v0 | release v1 | ret v4, v7", "`v9, v10 = rt text_add(v8, v0, v4)`: v8 has no reference to give away"),
        ("made its own and not put back", "v7 = rt block_own(v2) | v8 = load.ptr v7 + 16 | v9 = rt list_own(v8) | release v0 | release v1 | release v9 | ret v4, v7", "`v9 = rt list_own(v8)`: v8 has no reference to give away, and the place that has it still does afterwards"),
        ("the last item is only looked at", "v7 = rt list_own(v1) | v8 = load.int v7 + 16 | v9 = sub v8, v5 | v10 = item v7, v9, 8 + 32 | v11 = load.ptr v10 | store.int v7 + 16, v9 | release v0 | release v2 | ret v4, v7", "`ret v4, v7`: v11 still has 1 reference"),
        ("changed while others have it", "store.int v1 + 16, v4 | release v0 | release v2 | ret v4, v1", "`store.int v1 + 16, v4`: others may have the block of v1 too: `block_own` or `list_own` comes before a change"),
        ("only one of the two looks was wrong", "v7 = load.int v1 + 0 | v8 = eq v7, v5 | v9 = bool 1 | v10 = select v3, v9, v8 | br v10, b1, b2 |b1: | store.int v1 + 16, v4 | release v0 | release v2 | ret v4, v1 |b2: | release v0 | release v1 | release v2 | ret v4, v6", "others may have the block of v1 too"),
        ("retained and then changed", "v7 = rt list_own(v1) | retain v7 | store.int v7 + 16, v4 | release v7 | release v0 | release v2 | ret v4, v7", "others may have the block of v7 too"),
        ("a constant is changed", "v7 = static s0 | store.int v7 + 16, v4 | release v0 | release v1 | release v2 | ret v4, v7", "v7 is null or a constant and cannot be changed"),
        ("an error with a result", "release v1 | release v2 | ret v5, v0", "`ret v5, v0`: with status 1 nothing is given back, and v0 may be more than null"),
        ("the place of a change is forgotten", "v7, v8, v9 = rt change(v4, v4, v5, v1, v0) -> (int, ptr, ptr) | release v0 | release v2 | v10 = ne v7, v4 | br v10, b1, b2 |b1: | ret v5, v6 |b2: | release v8 | ret v4, v9", "b1, `ret v5, v6`: v8 still has 1 reference"),
        ("a function value releases what it borrows", "v7 = int 3 | v8 = rt block_new(v7) | v9, v10 = call f2(v8, v1) | release v2 | release v0 | ret v9, v10", "v8 still has 1 reference"),
        ("one of two is given away", "v7 = select v3, v0, v6 | release v0 | release v1 | release v2 | ret v4, v7", "v7 has no reference to give away"),
        ("some way of a switch forgets it", "release v1 | release v2 | switch v4 { 0: b1, 1: b2, else: b1 } |b1: | release v0 | ret v4, v6 |b2: | ret v4, v6", "b2, `ret v4, v6`: v0 still has 1 reference"),
    ] {
        let found = check(body);
        assert!(found.contains(want), "{what}:\ngives  {found}\nwanted {want}");
        assert_eq!(found.lines().count(), 1, "{what} is one mistake:\n{found}");
    }
}

/// Nobody can say how a function would be called that nobody calls.
#[test]
fn only_what_is_reached_is_looked_at() {
    let text = "export f0\nfunc f0 \"main\" () -> (int) {\nb0:\n  v0 = int 0\n  ret v0\n}\nfunc f1 \"alone\" (ptr) -> (int) {\nb0(v0: ptr):\n  v1 = int 0\n  ret v1\n}\n";
    verify_ownership(&parse(text).unwrap()).unwrap();
    assert!(verify_ownership(&parse(&text.replace("export f0", "export f0, f1")).unwrap()).is_err());
}
