//! Loops whose sums begin at the very edge of what an `Int` holds, in the interpreter and as code of the processor. Where the pass of
//! `ir::counters` takes a check away that was needed, the code gives a number where the interpreter gives an error.
use std::path::Path;
use tanda_core::hir;
use tanda_host::{LocalHost, Options as Allowed};
use tanda_native::{run, Engine, Limits, Options, Start};

const MAX: i64 = i64::MAX;

/// The loops: `@n` turns, `@c` and `@d` are added, `@s` is what the sum begins with.
const SHAPES: &[&str] = &[
    "let mut s = @s;\nfor i in 0..@n {\n  s += @c;\n}\ns",
    "let mut s = @s;\nfor i in 0..@n {\n  if i % 2 == 0 {\n    s += @c;\n  }\n}\ns",
    "let mut s = @s;\nfor i in 0..@n {\n  s += @c;\n  if i == 1 {\n    s += @d;\n  }\n}\ns",
    "let mut s = @s;\nfor i in 0..@n {\n  s -= @c;\n}\ns",
    "let mut s = @s;\nfor i in 0..@n {\n  s += i % @c;\n}\ns",
    "let mut s = @s;\nfor i in 0..@n {\n  s = s + @c;\n  s = s - @d;\n}\ns",
    "let mut s = @s;\nfor i in 0..@n {\n  if i == 1 {\n    continue;\n  }\n  s += @c;\n}\ns",
    "let mut s = @s;\nfor i in 0..@n {\n  s += @c;\n  if i == 1 {\n    break;\n  }\n}\ns + 1",
    "let mut s = @s;\nlet mut i = 0;\nwhile i < @n {\n  s += @c;\n  i += 1;\n}\ns",
    "let mut s = @s;\nlet mut i = 0;\nwhile i < @n {\n  i += 1;\n  s += @c;\n}\ns + @c",
    "let mut s = @s;\nfor j in 0..3 {\n  for i in 0..@n {\n    s += @c;\n  }\n}\ns",
    "let mut s = @s;\nfor i in 0..@n {\n  s += if i > 1 { @c } else { @d };\n}\ns",
    "let mut s = @s;\nlet n = @n;\nfor i in 0..n {\n  s += @c;\n}\ns",
    "let mut s = @s;\nlet mut t = 0;\nfor i in 0..@n {\n  s += @c;\n  t += 1;\n}\ns + t",
    // Added before the loop asks whether it goes on, which happens once more often than the body
    "let mut s = @s;\nlet mut i = 0;\nwhile {\n  s += @c;\n  i < @n\n} {\n  i += 1;\n}\ns",
];

fn programs() -> Vec<String> {
    let mut all = vec![];
    for shape in SHAPES {
        let down = shape.contains("-=");
        for n in [0i64, 1, 2, 3, 7] {
            for (c, d) in [(1i64, 1i64), (3, 2), (1 << 62, 1)] {
                // So far from the edge that the last turn ends right before it, on it or right behind it
                let mut begins = vec![0];
                for turns in [n - 1, n, n + 1, 3 * n] {
                    for off in [-1i64, 0, 1] {
                        let Some(far) = turns.max(0).checked_mul(c).and_then(|x| x.checked_add(off)) else { continue };
                        if (0..MAX).contains(&far) {
                            begins.push(if down { -MAX + far } else { MAX - far });
                        }
                    }
                }
                begins.sort_unstable();
                begins.dedup();
                for s in begins {
                    let text = shape.replace("@n", &n.to_string()).replace("@c", &c.to_string()).replace("@d", &d.to_string());
                    all.push(text.replace("@s", &s.to_string()));
                }
            }
        }
    }
    all
}

fn checks(module: &tanda_ir::Module) -> usize {
    let text = tanda_ir::print(module);
    text.matches("add.over").count() + text.matches("sub.over").count()
}

#[test]
fn sums_at_the_edge_end_like_in_the_interpreter() {
    let root = tempfile::tempdir().unwrap();
    let programs = programs();
    let (mut removed, mut failed) = (0, 0);
    for source in &programs {
        let program: hir::Program = tanda_check::check(&tanda_syntax::parse(source).unwrap(), source).unwrap();
        let host = host(root.path());
        let want = tanda_vm::run_counted(&program, &host, &tanda_vm::Limits::default());
        let ours = Options { engine: Engine::Machine, ..Options::default() };
        let found = run(&program, Start::Main, &host, &Limits::default(), &ours);
        assert_eq!(format!("{found:?}"), format!("{want:?}"), "{source}");
        failed += usize::from(want.0.is_err());
        let mut module = tanda_lower::lower(&program, &program.main).unwrap().module;
        let before = {
            let mut same = module.clone();
            tanda_ir::fewer_checks(&mut same);
            checks(&same)
        };
        tanda_ir::improve(&mut module, Default::default(), |_| None);
        removed += usize::from(checks(&module) < before);
    }
    // Both happen often, or this tests nothing.
    assert!(failed > programs.len() / 8, "{failed} of {} end with an error", programs.len());
    assert!(removed > programs.len() / 4, "{removed} of {} lost a check", programs.len());
    println!("{} programs: {failed} end with an error, {removed} have a sum without a check", programs.len());
}

fn host(root: &Path) -> LocalHost {
    LocalHost::new(Allowed { root: root.into(), ..Allowed::default() }).unwrap()
}
