//! What the verifier refuses, what the parser says, and what the interpreter notices.
use tanda_ir::build::Builder;
use tanda_ir::text::{parse, print, runs};
use tanda_ir::*;

fn refused(text: &str, why: &str) {
    let module = parse(text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    let error = verify::verify(&module).expect_err(text);
    assert!(error.contains(why), "{error}\n{text}");
}

fn body(code: &str) -> String {
    format!("func @f(%a: i64, %x: f64, %b: bool, %p: ptr) -> (i64) {{\n^entry:\n{code}\n}}")
}

#[test]
fn types_have_to_fit() {
    for (code, why) in [
        ("%c = iadd %a, %x\n ret %c", "%1 is F64 and not I64: %4 = iadd %0, %1"),
        ("%c = fadd %a, %x\n ret %a", "is I64 and not F64"),
        ("%c = band %a, %b\n ret %a", "is I64 and not Bool"),
        ("%c = cmp.eq %x, %x\n ret %a", "fcmp"),
        ("%c = cmp.lt %p, %p\n ret %a", "only whole numbers have an order"),
        ("%c = cmp.eq %p, %a\n ret %a", "is I64 and not Ptr"),
        ("%c = fcmp.ult %x, %x\n ret %a", "sign"),
        ("%c = select.f64 %b, %x, %a\n ret %a", "is I64 and not F64"),
        ("%c = load.i64 %a\n ret %c", "is I64 and not Ptr"),
        ("store.f64 %p, %a\n ret %a", "is I64 and not F64"),
        ("%c = addr %p + %x * 8\n ret %a", "is F64 and not I64"),
        ("%c = addr %p + %a * 0\n ret %a", "scale"),
        ("%c = step %b\n ret %a", "is Bool and not I64"),
        ("retain %a\n ret %a", "is I64 and not Ptr"),
        ("release %p, 0\n ret %a", "rt @drop"),
        ("ret %x", "is F64 and not I64"),
        ("ret", "0 values and not 1"),
        ("ret %a, %a", "2 values and not 1"),
        ("fail", "does not say that it fails"),
        ("br %a, ^c, ^c\n^c:\n ret %a", "is I64 and not Bool"),
        ("switch %x [else: ^c]\n^c:\n ret %a", "is F64 and not I64"),
        ("switch %a [1: ^c, 1: ^c, else: ^c]\n^c:\n ret %a", "the case 1 is there twice"),
        ("jump ^c\n^c(%d: i64):\n ret %d", "0 values and not 1, for ^1"),
        ("jump ^c(%x)\n^c(%d: i64):\n ret %d", "is F64 and not I64, for ^1"),
        ("%c = call @f(%a)\n ret %c", "1 values and not 4"),
        ("place 2147483648..2147483649\n ret %a", "too far"),
        ("jump ^entry", "first block"),
    ] {
        refused(&body(code), why);
    }
}

#[test]
fn a_value_exists_before_it_is_used() {
    for code in [
        "%c = iadd %d, %a\n %d = iadd %a, %a\n ret %c",
        "%c = iadd %c, %a\n ret %c",
        // Only one of two ways makes it.
        "br %b, ^one, ^two\n^one:\n %c = iadd %a, %a\n jump ^two\n^two:\n ret %c",
        // Made later in a loop
        "jump ^head\n^head:\n br %b, ^turn, ^out\n^turn:\n %c = iadd %a, %a\n jump ^head\n^out:\n ret %c",
        // At the end of the block that hands it over it is there, in the other one it is not.
        "br %b, ^one(%a), ^two(%c)\n^one(%c: i64):\n ret %c\n^two(%d: i64):\n ret %d",
    ] {
        refused(&body(code), "may not exist yet");
    }
    // Every way makes it, and blocks that nobody gets to do not matter.
    for code in [
        "%c = iadd %a, %a\n br %b, ^one, ^two\n^one:\n jump ^two\n^two:\n ret %c",
        "ret %a\n^lost:\n %c = iadd %a, %a\n jump ^lost2\n^lost2:\n ret %c",
        "jump ^last\n^middle:\n ret %c\n^last:\n %c = iadd %a, %a\n jump ^middle",
    ] {
        verify::verify(&parse(&body(code)).unwrap()).unwrap();
    }
}

#[test]
fn declarations_are_looked_at() {
    refused("rt @a(f64)", "as its bits");
    refused("rt @a() -> (f64)", "as its bits");
    refused("rt @a() -> (i64, i64)", "more than one result");
    refused("rt @a() fails pure", "pure");
    refused("rt @a(i64, i64, i64, i64, i64, i64, i64, i64)", "more than 7");
    refused("rt @drop(ptr)", "(ptr, i64)");
    refused("data @a { bytes \"abc\", i64 1 }", "which 8 does not divide");
    refused("data @a { i64 1 }\nfunc @f() {\n^e:\n %a = data @a + 9\n ret\n}", "outside of the data");
}

/// Modules that the parser cannot give, but a pass could make.
#[test]
fn numbers_that_lead_nowhere() {
    let good = parse(&body("%c = iadd %a, %a\n ret %c")).unwrap();
    verify::verify(&good).unwrap();
    let bad = |why: &str, change: &dyn Fn(&mut Module)| {
        let mut module = good.clone();
        change(&mut module);
        let error = verify::verify(&module).expect_err(why);
        assert!(error.contains(why), "{error}");
        print(&module);
    };
    bad("leads to function 5", &|m| m.doors = vec![5]);
    bad("not made anywhere", &|m| m.funcs[0].blocks[0].insts[0].op = Op::Bin(Bin::Add, 0, 99));
    bad("made twice", &|m| m.funcs[0].blocks[0].insts[0].out = 0);
    bad("no type", &|m| m.funcs[0].blocks[0].insts[0].out = 9);
    bad("its results are", &|m| m.funcs[0].values[4] = Type::F64);
    bad("no block ^7", &|m| m.funcs[0].blocks[0].end = End::Jump(Target { block: 7, args: vec![] }));
    bad("not there", &|m| m.funcs[0].blocks[0].insts[0].op = Op::Call(3, vec![]));
    bad("no such slot", &|m| {
        m.funcs[0].values.push(Type::Ptr);
        m.funcs[0].blocks[0].insts.push(Inst { op: Op::Slot(0), out: 5, outs: 1 });
    });
    bad("is not there", &|m| m.data.push(Data { name: "d".into(), items: vec![Item::Code(9)] }));
    bad("there twice", &|m| m.funcs.push(m.funcs[0].clone()));
    bad("cannot be the name", &|m| m.funcs[0].name = "a b".into());
    bad("has no block", &|m| m.funcs[0].blocks.clear());
    bad("NONE", &|m| m.funcs[0].blocks[0].insts[0].outs = 0);
}

#[test]
fn messages_of_the_parser() {
    for (text, why) in [
        ("func @f() {\n^a:\n %x = wat %y\n ret\n}", "line 3: unknown instruction wat"),
        ("func @f() {\n^a:\n jump ^b\n}", "there is no block ^b"),
        ("func @f() {\n^a:\n ret\n^a:\n ret\n}", "line 4: ^a is there twice"),
        ("func @f() {\n^a:\n ret %x\n}", "%x is not made anywhere"),
        ("func @f() {\n^a:\n %x = iconst 1\n %x = iconst 2\n ret\n}", "%x is made twice"),
        ("func @f() {\n^a:\n %x = call @g()\n ret\n}", "there is no function @g"),
        ("func @f() {\n^a:\n callrt @g()\n ret\n}", "rt @g has to be declared"),
        ("func @f() {\n^a:\n %x = iconst 9223372036854775808\n ret\n}", "not a whole number"),
        ("func @f() {\n^a:\n %x, %y = iconst 1\n ret\n}", "1 results and not 2"),
        ("func @f() {\n^a:\n iconst 1\n ret\n}", "1 results and not 0"),
        ("func @f() {\n^a:\n ret\n}\nfunc @f() {\n^a:\n ret\n}", "@f is there twice"),
        ("data @a { bytes \"abc }", "a text is not closed"),
        ("?", "line 1: unknown sign"),
        ("func @f() {", "expected a name with ^"),
    ] {
        let error = parse(text).expect_err(text);
        assert!(error.contains(why), "{error}\n{text}");
    }
    assert!(runs("; run @f(1) 2").is_err());
    assert!(runs("; run @f(1) = 2 in 5").is_err());
}

/// Broken text gives a message and never a panic: every example, cut off at every place, and with each sign left out.
#[test]
fn broken_text_is_no_surprise() {
    let (_, text) = toy::PROGRAMS.iter().find(|(name, _)| *name == "fib").unwrap();
    let text = &text[text.find("door").unwrap()..];
    for i in 0..text.len() {
        for broken in [text[..i].to_string(), format!("{}{}", &text[..i], &text[i + 1..])] {
            if let Ok(module) = parse(&broken) {
                let _ = verify::verify(&module);
            }
        }
    }
}

fn run(module: &Module, args: &[u64], budget: u64) -> Result<interp::Outcome, String> {
    verify::verify(module).unwrap();
    let program = interp::load(module, &toy::find)?;
    let mut context = toy::Context::new(None);
    // SAFETY: the tests only use their own slots.
    unsafe { program.run(std::ptr::from_mut(&mut context).cast(), 0, args, &mut { budget }) }
}

#[test]
fn the_interpreter_notices_what_is_not_allowed() {
    let f = |code: &str| parse(&format!("func @f(%a: i64) -> (i64) {{\n slot $s: 16\n^entry:\n %s = slot $s\n{code}\n}}")).unwrap();
    for (code, why) in [
        ("%x = idiv %a, %a\n ret %x", "do not allow 0"),
        ("unreachable", "nobody should get here"),
        ("jump ^on\n^on:\n jump ^on", "runs for too long"),
        ("%n = null\n %x = load.i64 %n + 8\n ret %x", "memory at"),
        ("%x = load.i64 %s + 4\n ret %x", "does not divide"),
        ("%b = load.bool %s\n ret %a", "a Bool in memory"),
        ("%x = calli %s(%a): (i64) -> (i64)\n ret %x", "not the address of a function"),
        ("%c = code @f\n calli %c(): ()\n ret %a", "another signature"),
    ] {
        let error = run(&f(code), &[0], 1000).expect_err(code);
        assert!(error.contains(why), "{error}\n{code}");
    }
    let unknown = parse("rt @nobody()\nfunc @f() {\n^a:\n ret\n}").unwrap();
    assert_eq!(run(&unknown, &[], 10).unwrap_err(), "the runtime has no function nobody");
    assert!(run(&f("ret %a"), &[], 10).is_err());
}

#[test]
fn the_builder_makes_what_the_parser_reads() {
    let mut b = Builder::new("add", &[Type::I64, Type::I64], &[Type::I64], true);
    let wrong = b.cold_block(&[]);
    let (x, y) = (b.param(0, 0), b.param(0, 1));
    let sum = b.op(Op::Checked(Checked::Add, x, y));
    b.leave_if(sum + 1, wrong);
    b.end(End::Return(vec![sum]));
    assert!(b.done());
    b.block = wrong;
    b.op(Op::Place(Place { start: 3, end: 8 }));
    b.end(End::Fail);
    let module = Module { funcs: vec![b.func], doors: vec![0], ..Module::default() };
    let text = "func @add(%0: i64, %1: i64) -> (i64) fails {\n^0:\n  %2, %3 = iadd.o %0, %1\n  br %3, ^1, ^2\n^1 cold:\n  place 3..8\n  fail\n^2:\n  ret %2\n}\n";
    assert_eq!(print(&module), format!("door @add\n\n{text}"));
    assert_eq!(parse(&print(&module)).unwrap(), module);
    assert_eq!(run(&module, &[40, 2], 10), Ok(interp::Outcome::Done(vec![42])));
    assert_eq!(run(&module, &[i64::MAX as u64, 1], 10), Ok(interp::Outcome::Failed));
}

/// `uses` and `uses_mut` have the same list, and so have the two for the ends of blocks.
#[test]
fn both_lists_of_uses_are_the_same() {
    for (_, text) in toy::PROGRAMS {
        for f in parse(text).unwrap().funcs {
            for block in f.blocks {
                for mut inst in block.insts {
                    let (mut a, mut b) = (vec![], vec![]);
                    uses(&inst.op, |v| a.push(v));
                    uses_mut(&mut inst.op, |v| b.push(*v));
                    assert_eq!(a, b);
                }
                let (mut a, mut b, mut end) = (vec![], vec![], block.end);
                end_uses(&end, |v| a.push(v));
                end_uses_mut(&mut end, |v| b.push(*v));
                assert_eq!(a, b);
            }
        }
    }
}

#[test]
fn who_dominates_whom() {
    // 0 -> 1 -> (2, 3) -> 4 -> 1, 4 -> 5, and 6 is lost.
    let jump = |to: &[Block]| {
        let t = |b: &Block| Target { block: *b, args: vec![] };
        match to {
            [a] => End::Jump(t(a)),
            [a, b] => End::Branch { cond: 0, yes: t(a), no: t(b) },
            _ => End::Return(vec![]),
        }
    };
    let blocks = [&[1][..], &[2, 3], &[4], &[4], &[1, 5], &[], &[4]].map(|to| BlockData { end: jump(to), ..BlockData::default() });
    let g = graph::graph(&Func { blocks: blocks.to_vec(), ..Func::default() });
    assert_eq!(g.parent, [graph::NOWHERE, 0, 1, 1, 1, 4, graph::NOWHERE]);
    assert_eq!(g.order.len(), 6);
    assert_eq!(g.before[1], [0, 4]);
    assert_eq!(g.before[4].len(), 2);
    assert!(g.dominates(1, 5) && g.dominates(5, 5) && !g.dominates(2, 4) && !g.dominates(5, 1) && !g.reached(6));
}
