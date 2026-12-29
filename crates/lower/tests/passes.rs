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
