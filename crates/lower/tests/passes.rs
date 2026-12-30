//! What the passes of `ir` make of lowered programs.
mod common;
use common::*;

/// The text of the whole module after the passes, as `tanda --native` runs it
fn improved(source: &str) -> String {
    let program = compiled(source);
    let mut module = lowered(&program, &program.main).module;
    tanda_ir::improve(&mut module, Default::default(), |_| None);
    tanda_ir::print(&module)
}

/// A list that only a variable has is changed in place, and nobody asks again on each turn of a loop whether somebody else has it.
#[test]
fn a_list_that_a_loop_appends_to_is_not_asked_about() {
    let text = improved("let mut xs: [Int] = [];\nfor i in 0..10 {\n  xs.push(i);\n}\nxs.len()");
    assert!(text.contains("list_room") && !text.contains("select"), "{text}");
}

/// The same when what is appended is made by a loop of its own, and the items are counted by both.
#[test]
fn a_list_that_map_builds_around_a_loop_is_not_asked_about() {
    let text =
        improved("let table = (0..256).map(|n| {\n  let mut c = n;\n  for _ in 0..8 {\n    c = c.shr(1);\n  }\n  c\n});\ntable.len()");
    assert!(text.contains("list_room") && !text.contains("select"), "{text}");
}

/// The pass has a most of rounds, and loops one after the other whose counter does not go by the same number on each turn do not use
/// them up either: the length of the list is loaded as often after thirty loops as after two.
#[test]
fn many_loops_with_uneven_steps_are_all_looked_at() {
    for step in ["j@ += s;", "if t > 3 { j@ += 2; } else { j@ += 1; }"] {
        let loads = |loops: usize| {
            let mut source = String::from("let xs = [1, 2, 3];\nlet s = xs[0];\nlet mut t = xs.len();\n");
            for k in 0..loops {
                source += &format!("let mut j@ = 0;\nwhile j@ < 10 {{ {step} }}\n").replace('@', &k.to_string());
            }
            improved(&(source + "t + xs.len()")).matches("load.int").count()
        };
        assert_eq!(loads(30), loads(2), "{step}");
    }
}

/// A sum that goes up at most so often as a loop turns has no check of overflow. One that the loop does not bound keeps it.
#[test]
fn a_sum_that_the_turns_bound_is_not_checked() {
    let checked = |source: &str| improved(source).matches("add.over").count();
    assert_eq!(checked("let mut even = 0;\nfor i in 0..1000 {\n  if i % 2 == 0 {\n    even += 1;\n  }\n}\neven"), 0);
    assert_eq!(checked("let xs = [1, 2];\nlet mut n = 0;\nfor x in xs {\n  n += 1;\n}\nn"), 0);
    assert_eq!(checked("let mut s = 0;\nfor i in 0..1000 {\n  s += i % 7;\n}\ns"), 0);
    // What is added may be anything.
    assert_eq!(checked("let xs = [1, 2];\nlet mut s = 0;\nfor x in xs {\n  s += x;\n}\ns"), 1);
    // The loop does not bound its turns.
    assert_eq!(checked("let mut s = 0;\nlet mut x = 7;\nwhile x > 1 {\n  x = x / 2;\n  s += 1;\n}\ns"), 1);
    // The sum goes on through an outer loop, which this does not follow.
    assert!(checked("let mut s = 0;\nfor j in 0..3 {\n  for i in 0..5 {\n    s += 1;\n  }\n}\ns") >= 1);
}
