//! The examples in `programs/`: they pass the verifier, do what their lines `; run` say, and stay the same as text.
use tanda_ir::text::{parse, print, runs};
use tanda_ir::{interp, toy, verify};

fn check(name: &str, text: &str) {
    let module = parse(text).unwrap_or_else(|e| panic!("{name}: {e}"));
    verify::verify(&module).unwrap_or_else(|e| panic!("{name}: {e}"));
    let program = interp::load(&module, &toy::find).unwrap_or_else(|e| panic!("{name}: {e}"));
    let mut budget = 10_000_000;
    let mut call = |context: &mut toy::Context, func: u32, args: &[u64]| {
        let context = std::ptr::from_mut(context).cast();
        // SAFETY: the examples use addresses correctly, and the context is the one of `toy`.
        Ok(match unsafe { program.run(context, func, args, &mut budget) }? {
            interp::Outcome::Done(results) => Some(results),
            interp::Outcome::Failed => None,
        })
    };
    toy::check(&module, text, &mut call).unwrap_or_else(|e| panic!("{name}: {e}"));
}

#[test]
fn they_do_what_they_say() {
    for (name, text) in toy::PROGRAMS {
        assert!(!runs(text).unwrap().is_empty(), "{name}");
        check(name, text);
    }
}

#[test]
fn text_and_module_are_the_same_thing() {
    for (name, text) in toy::PROGRAMS {
        let module = parse(text).unwrap();
        let printed = print(&module);
        let again = parse(&printed).unwrap_or_else(|e| panic!("{name}: {e}\n{printed}"));
        assert_eq!(again, module, "{name}");
        assert_eq!(print(&again), printed, "{name}");
        // The printed text still does the same.
        let lines: String = text.lines().filter(|l| l.starts_with("; run ")).map(|l| format!("{l}\n")).collect();
        check(name, &(lines + &printed));
    }
}

/// Every instruction is in some example, so that a backend that runs them all has met everything.
#[test]
fn nothing_is_missing() {
    let all: String = toy::PROGRAMS.iter().map(|(_, text)| *text).collect();
    let words = "iconst fconst bconst null data code slot iadd isub imul imulh idiv irem iand ior ixor ishl ishr ushr iadd.o isub.o
        imul.o idiv.o irem.o band bor bxor cmp.eq cmp.ne cmp.lt cmp.le cmp.gt cmp.ge cmp.ult cmp.ule cmp.ugt cmp.uge fadd fsub fmul fdiv
        fneg fabs fsqrt fcmp.eq fcmp.ne fcmp.lt fcmp.le fcmp.gt fcmp.ge select.i64 select.f64 select.bool select.ptr i2f b2i f2bits bits2f
        f2i.o addr load.i64 load.f64 load.bool load.ptr load.u8 load.u32 store.i64 store.f64 store.bool store.ptr store.u8 store.u32
        call calli callrt retain retain? release release? unique step enter leave place jump br switch ret fail unreachable";
    let code: Vec<&str> = all.lines().filter(|l| !l.starts_with(';')).flat_map(str::split_whitespace).collect();
    let missing: Vec<&str> = words.split_whitespace().filter(|w| !code.contains(w)).collect();
    assert_eq!(missing, Vec::<&str>::new());
}
