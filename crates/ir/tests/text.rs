//! The text form: what is printed is read as the same module, and mistakes are said with their line.
use tanda_ir::*;

const FORMS: &str = include_str!("forms.ir");

fn without_comments(text: &str) -> String {
    text.lines().filter(|l| !l.starts_with(';')).map(|l| format!("{l}\n")).collect()
}

#[test]
fn every_form_is_the_same_again() {
    let module = parse(FORMS).unwrap();
    let text = print(&module);
    assert_eq!(text, without_comments(FORMS));
    assert_eq!(parse(&text).unwrap(), module);
    let Static::Text(_, bytes) = &module.statics[0];
    assert_eq!(bytes, "a \"quoted\" \\ text\n\r\t\0é~".as_bytes());
    assert_eq!(module.funcs[1].name, "floats \"ñ\"");
    assert_eq!(module.exports, [0, 1]);
    assert_eq!(module.funcs[4].kinds[5], Kind::Ptr);
}

#[test]
fn other_ways_to_write_the_same() {
    let long = "export f0\nfunc f0 \"é\" () -> (int, ptr) {\n  b0:  ; begins\n\n v0=int 0x10\n v1 = null\n v2 = load.int v1\nret v0,v1\n}";
    let module = parse(long).unwrap();
    assert_eq!(
        print(&module),
        "export f0\n\nfunc f0 \"\\xc3\\xa9\" () -> (int, ptr) {\nb0:\n  v0 = int 16\n  v1 = null\n  v2 = load.int v1 + 0\n  ret v0, v1\n}\n"
    );
}

/// A wrong module can be printed and read too: a report shows it, and the verifier is tested with it.
#[test]
fn wrong_modules_are_the_same_again() {
    let mut module = parse(FORMS).unwrap();
    module.funcs[0].kinds[9] = Kind::Ptr;
    module.funcs[0].kinds[15] = Kind::Float;
    module.funcs[3].blocks[0].insts[3].op = Op::Rt(999, vec![7]);
    module.funcs[3].blocks[0].insts[4].op = Op::Call(77, vec![700]);
    module.funcs[3].blocks[0].insts[4].out = vec![];
    module.funcs[2].blocks[0].end = End::Jump(To { block: 9, args: vec![1] });
    module.funcs[2].kinds.push(Kind::Float);
    module.funcs[4].blocks.clear();
    module.layouts[2].parts.push(PartAt { mem: Mem::Int, at: 7, nullable: true });
    let text = print(&module);
    assert!(text.contains("v9: ptr = and v8, v0") && text.contains("v5 = rt ?999(v7) -> (ptr)"), "{text}");
    assert_eq!(parse(&text).unwrap(), module);
}

#[test]
fn mistakes_have_a_line() {
    let func = |body: &str| format!("func f0 \"f\" (int) -> (int) {{\nb0(v0: int):\n{body}\n}}\n");
    for (text, want) in [
        ("layout l1 8 { }".to_string(), "line 1: this has to be l0"),
        ("\nblock k0 heap".into(), "line 2: no kind of block `heap`"),
        ("layout l0 8 { word @0 }".into(), "line 1: no kind of part `word`"),
        ("layout l0 -8 { }".into(), "line 1: -8 does not fit here"),
        ("static s0 text k0 \"abc".into(), "line 1: the text has no end"),
        ("static s0 text k0 \"\\q\"".into(), "line 1: an escape is one of"),
        ("static s0 text k0 \"\\x4\"".into(), "line 1: `\\x` wants two digits"),
        ("site 1 0 0 f0".into(), "line 1: this has to be site 0"),
        ("export f0 f1".into(), "line 1: wanted the end of the line, found `f1`"),
        ("funk f0".into(), "line 1: `funk` begins no declaration"),
        ("func f0 \"f\" (int) -> (int) {\nb0(v0: int):".into(), "line 2: the function has no `}`"),
        (func("  v1 = add v0\n  ret v1"), "line 3: wanted `,`, found the end of the line"),
        (func("  v1 = plus v0, v0\n  ret v1"), "line 3: no operation `plus`"),
        (func("  v1 = int 9223372036854775808\n  ret v1"), "line 3: 9223372036854775808 does not fit here"),
        (func("  v1 = int 99999999999999999999\n  ret v1"), "line 3: `99999999999999999999` is no number with 64 bits"),
        (func("  v1, v2 = int 1\n  ret v1"), "line 3: nothing says the kind of v2: write `v2: int`"),
        (func("  v0 = int 1\n  ret v0"), "line 3: v0 is made twice"),
        (func("  v2 = int 1\n  ret v0"), "line 5: v1 is made nowhere"),
        (func("  v1 = rt nothing(v0)\n  ret v0"), "line 3: the runtime has no `nothing`"),
        (func("  v1 = rt constant(v0)\n  ret v0"), "line 3: wanted `->`"),
        (func("  v1 = int 1"), "line 4: the block before has no end"),
        (func("  ret v0\n  ret v0"), "line 4: this stands in no block"),
        (func("  switch v0 { 1: b0 }"), "line 3: wanted `,`, found `}`"),
        (func("  jump x"), "line 3: wanted `b` with a number, found `x`"),
        (func("  jump b0 é"), "line 3: a sign that means nothing: \\u{e9}"),
        (func("  v999999999 = int 1\n  ret v0"), "line 3: v999999999 is far away"),
    ] {
        let error = parse(&text).expect_err(&text);
        assert!(error.starts_with(want), "{text}\ngives  {error}\nwanted {want}");
    }
}

/// Broken text is refused and never crashes.
#[test]
fn any_text_can_be_read() {
    let bytes = FORMS.as_bytes();
    let mut seed = 1u64;
    let mut random = |below: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % below
    };
    for _ in 0..3000 {
        let from = random(bytes.len());
        let mut piece = bytes[from..(from + 1 + random(400)).min(bytes.len())].to_vec();
        for _ in 0..random(4) {
            let at = random(piece.len());
            piece[at] = bytes[random(bytes.len())];
        }
        let _ = parse(&String::from_utf8_lossy(&piece));
        let mut whole = bytes.to_vec();
        whole[from] = bytes[random(bytes.len())];
        if let Ok(module) = parse(&String::from_utf8_lossy(&whole)) {
            assert_eq!(parse(&print(&module)).unwrap(), module);
        }
    }
}

#[test]
fn the_page_is_right() {
    let page = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ir.md")).unwrap().replace("\r\n", "\n");
    let mut found = 0;
    for frame in page.split("```ir\n").skip(1) {
        let text = frame.split("```").next().unwrap();
        let module = parse(text).unwrap_or_else(|e| panic!("{e}\n{text}"));
        assert_eq!(print(&module), text);
        found += 1;
    }
    assert!(found > 0);
}
