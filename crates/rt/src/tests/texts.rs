//! Lists, texts, and what works on any type
use super::*;
use tanda_ir::{ASCII, ROOM};

fn marked(block: u64) -> bool {
    unsafe { heap::read::<u32>(block as *const u8, 12) & ASCII != 0 }
}
fn room_of(block: u64) -> u64 {
    unsafe { heap::read(block as *const u8, ROOM) }
}

#[test]
fn boxes() {
    let mut plan = Plan::new();
    let wide = plan.ty("(Str, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int)");
    let block = plan.tables.types.list[wide as usize].block.unwrap();
    plan.test(Limits::default(), |kit| {
        let new = kit.rt("block_new", &[block.into()], &[]).a;
        assert_eq!((count_of(new), unsafe { heap::read::<u64>(new as *const u8, 16) }), (1, 0));
        let text = kit.text("inside of it");
        unsafe { heap::write(new as *mut u8, 16, text) };
        assert_eq!(kit.rt("block_own", &[new], &[]).a, new);
        kit.keep(new);
        let copy = kit.rt("block_own", &[new], &[]).a;
        assert_ne!(copy, new);
        assert_eq!((count_of(new), count_of(copy), count_of(text)), (1, 1, 2));
        kit.free(new);
        // As compiled code does it when the count became 0
        unsafe { heap::write(copy as *mut u8, 0, 0i64) };
        kit.rt("free", &[copy], &[]);
        assert_eq!(kit.run.in_use(), (0, 0));
    });
}

#[test]
fn lists() {
    let mut plan = Plan::new();
    let list = plan.ty("[Str]");
    let kind = plan.tables.types.list[list as usize].block.unwrap() as u64;
    let limits = Limits { items: 40, ..Limits::default() };
    plan.test(limits, |kit| {
        let new = kit.rt("list_new", &[kind, 3], &[]).a;
        assert_eq!((len_of(new), room_of(new), count_of(new)), (0, 3, 1));
        let more = kit.rt("list_room", &[new, 2, 1], &[]);
        assert_eq!(more, Pair { a: 0, b: new });
        // Growing doubles.
        let grown = kit.rt("list_room", &[new, 4, 1], &[]).b;
        assert_eq!(room_of(grown), 6);
        let words = kit.one("[Str]", strs(&["one", "two", "three"]));
        let both = kit.rt("list_extend", &[grown, words, 1], &[]).b;
        let both = kit.rt("list_extend", &[both, words, 1], &[]).b;
        kit.keep(both);
        let own = kit.rt("list_own", &[both], &[]).a;
        assert_ne!(own, both);
        assert_eq!(count_of(both), 1);
        assert_eq!(kit.take("[Str]", &[own]), strs(&["one", "two", "three", "one", "two", "three"]));
        kit.fails("list_room", &[both, 35, 1], &[], "R009 a list of more than 40 values");
        // Never more room than items are allowed: compiled code only asks for room when there is none.
        let new = kit.rt("list_new", &[kind, 25], &[]).a;
        let new = kit.rt("list_room", &[new, 26, 1], &[]).b;
        assert_eq!(room_of(new), 40);
        kit.free(new);
        // To itself, when somebody else has it too
        kit.keep(words);
        let twice = kit.rt("list_extend", &[words, words, 1], &[]).b;
        assert_eq!(kit.take("[Str]", &[twice]), strs(&["one", "two", "three", "one", "two", "three"]));
        kit.free(words);
        assert_eq!(kit.steps(), 0);
    });
}

#[test]
fn ranges_cost_when_asked() {
    let mut plan = Plan::new();
    let list = plan.ty("[Int]");
    let kind = plan.tables.types.list[list as usize].block.unwrap() as u64;
    plan.test(Limits { items: 1000, ..Limits::default() }, |kit| {
        let range = |a: i64, b: i64, costs| [kind, a as u64, b as u64, 1, costs];
        let free = kit.rt("list_range", &range(-3, 97, 0), &[]).b;
        assert_eq!((kit.steps(), len_of(free)), (0, 100));
        assert_eq!(kit.take("[Int]", &[free]), ints(&(-3..97).collect::<Vec<_>>()));
        let paid = kit.rt("list_range", &range(0, 100, 1), &[]).b;
        assert_eq!(kit.steps(), 3);
        kit.free(paid);
        let empty = kit.rt("list_range", &range(5, 0, 1), &[]).b;
        assert_eq!(kit.take("[Int]", &[empty]), ints(&[]));
        kit.fails("list_range", &range(i64::MIN, i64::MAX, 1), &[], "R009 a list of more than 1000 values");
    });
}

#[test]
fn items_without_size() {
    let mut plan = Plan::new();
    let list = plan.ty("[()]");
    let kind = plan.tables.types.list[list as usize].block.unwrap() as u64;
    plan.test(Limits::default(), |kit| {
        let new = kit.rt("list_new", &[kind, 1 << 40], &[]).a;
        let new = kit.rt("list_room", &[new, 1000, 1], &[]).b;
        kit.free(new);
    });
}

#[test]
fn texts_grow() {
    Plan::new().test(Limits { bytes: 5000, ..Limits::default() }, |kit| {
        let (abc, accent) = (kit.text("abc"), kit.text("é"));
        assert!(marked(abc) && !marked(accent));
        let mut text = kit.text("");
        assert!(count_of(text) < 0, "there is one empty text");
        text = kit.rt("text_add", &[text, abc, 1], &[]).b;
        assert_eq!(text, abc);
        text = kit.rt("text_add", &[text, abc, 1], &[]).b;
        assert!(text != abc && marked(text));
        let mut moves = 0;
        for _ in 0..500 {
            let new = kit.rt("text_add", &[text, abc, 1], &[]).b;
            moves += usize::from(new != text);
            text = new;
        }
        assert!(moves < 12, "{moves} copies");
        text = kit.rt("text_add", &[text, accent, 1], &[]).b;
        assert!(!marked(text));
        assert_eq!(kit.rt("text_equal", &[text, text], &[]).a, 1);
        assert_eq!(kit.rt("text_equal", &[text, abc], &[]).a, 0);
        kit.keep(text);
        let twice = kit.rt("text_add", &[text, text, 1], &[]).b;
        assert_eq!(kit.steps(), 0, "compiled code counts it");
        assert_eq!((len_of(twice), len_of(text)), (3016, 1508));
        kit.fails("text_add", &[twice, twice, 1], &[], "R009 a text of more than 5000 bytes");
        [text, abc, accent].into_iter().for_each(|t| kit.free(t));
    });
}

#[test]
fn joins_count_their_parts() {
    let limits = Limits { bytes: 10_000, ..Limits::default() };
    Plan::new().test(limits, |kit| {
        let big = "x".repeat(2047);
        let (a, b, c) = (kit.text(&big), kit.text("é"), kit.text(&big));
        for (costs, steps) in [(0, 1), (1, 1 + 4), (2, 1 + 4 + 2), (3, 1 + 4 + 2)] {
            let joined = kit.rt("text_join", &[3, costs, 1], &[a, b, c]).b;
            assert_eq!(kit.take("Str", &[joined]), Value::str(format!("{big}é{big}")));
            assert_eq!(kit.steps(), steps);
        }
        let empty = kit.text("");
        assert_eq!(kit.rt("text_join", &[3, 0, 1], &[empty, b, empty]).b, b);
        kit.free(b);
        assert_eq!(kit.rt("text_join", &[0, 0, 1], &[]).b, empty);
        kit.fails("text_join", &[5, 0, 1], &[a, a, a, a, a], "R009 a text of more than 10000 bytes");
        [a, b, c].into_iter().for_each(|t| kit.free(t));
    });
}

#[test]
fn characters() {
    Plan::new().test(Limits::default(), |kit| {
        let text = kit.text("aé日😀");
        let (mut at, mut seen) = (0, vec![]);
        loop {
            let next = kit.rt("next_char", &[text, at], &[]);
            if next.a == 0 {
                break;
            }
            at = next.b;
            seen.push(kit.take("Str", &[next.a]));
        }
        assert_eq!(Value::list(seen), strs(&["a", "é", "日", "😀"]));
        kit.free(text);
    });
}

#[test]
fn any_type() {
    let mut plan = Plan::new();
    let (row, floats) = (plan.ty("(Int, [Float])"), plan.ty("[Float]"));
    let (json, float) = (plan.ty("Json"), plan.ty("Float"));
    let (int, text) = (plan.ty("Int"), plan.ty("Str"));
    plan.test(Limits::default(), |kit| {
        let list = |items: &[f64]| Value::list(items.iter().map(|x| Value::Float(*x)).collect());
        let (a, b) = (kit.one("[Float]", list(&[1.0; 100])), kit.one("[Float]", list(&[1.0; 64])));
        let two = |a: u64, b: u64| [1, a, 1, b];
        // The weight of a record is 0.
        assert_eq!(kit.rt("equal", &[row.into(), 1], &two(a, a)), Pair { a: 0, b: 1 });
        assert_eq!((kit.rt("equal", &[row.into(), 1], &two(a, b)), kit.steps()), (Pair { a: 0, b: 0 }, 0));
        assert_eq!((kit.rt("equal", &[floats.into(), 1], &[a, b]).b, kit.steps()), (0, 2));
        assert_eq!((kit.rt("order", &[floats.into(), 1], &[a, b]).b, kit.steps()), (2, 4));
        assert_eq!((kit.rt("same", &[floats.into()], &[a, a]).a, kit.steps()), (1, 4));
        let nan = f64::NAN.to_bits();
        assert_eq!(kit.rt("order", &[float.into(), 1], &[nan, nan]).b, 3);
        assert_eq!(kit.rt("equal", &[float.into(), 1], &[nan, nan]).b, 0);
        assert_eq!(kit.rt("equal", &[float.into(), 1], &[0, (-0.0f64).to_bits()]).b, 1);
        let j = kit.one("Json", ints(&(0..64).collect::<Vec<_>>()));
        assert_eq!((kit.rt("equal", &[json.into(), 1], &[j, j]).b, kit.steps()), (1, 6));

        assert_eq!((kit.rt("print", &[json.into(), 1], &[j]).a, kit.steps()), (0, 8));
        assert_eq!(kit.rt("print", &[int.into(), 1], &[7]).a, 0);
        assert_eq!(kit.said()[1], "7");
        let shape = kit.text(">5");
        let shown = kit.rt("format", &[int.into(), shape, 1], &[42]).b;
        assert_eq!(kit.take("Str", &[shown]), Value::str("   42"));
        let word = kit.text("word");
        let refused = kit.text("+");
        let error = "R004 format \"+\" is for numbers, this is Str";
        kit.fails("format", &[text.into(), refused, 1], &[word], error);
        assert_eq!(kit.rt("show", &[text.into()], &[word]).a, word);
        kit.free(word);
        [a, b, j, shape, word, refused].into_iter().for_each(|t| kit.free(t));
        let rest = kit.rt("float_rem", &[(-7.5f64).to_bits(), 2f64.to_bits()], &[]).a;
        assert_eq!(f64::from_bits(rest), -1.5);
    });
}
