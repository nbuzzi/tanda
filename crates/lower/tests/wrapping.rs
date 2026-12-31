//! `--wrap-overflow` is made before any pass: the operation is one that wraps, and no check is left for a pass to lean on.
mod common;

use tanda_lower::{lower_plain, lower_plain_as, Whole};

#[test]
fn only_what_the_program_writes_wraps() {
    let ops = |source: &str, whole| {
        common::deep(|| {
            let program = common::compiled(source);
            let module = lower_plain_as(&program, &program.main, whole).unwrap().module;
            tanda_ir::verify(&module).unwrap();
            tanda_ir::print(&module).matches(".over").count()
        })
    };
    let written = "let mut x = [1, 2][0]; x += 3; x -= 1; x *= 2; -x + x * x - x";
    assert!(ops(written, Whole::Checked) >= 7);
    assert_eq!(ops(written, Whole::Wrapping), 0);
    // The end of a range, `abs` and what divides by -1 are not written `+`, `-` or `*`.
    let others = "let n = [3][0]; let d = [-1][0]; let mut s = n.abs(); for i in 0..=n { s = i / d; } s";
    assert_eq!(ops(others, Whole::Wrapping), ops(others, Whole::Checked));
    assert!(ops(others, Whole::Wrapping) > 0);
    // Without the option the module is the one of before.
    common::deep(|| {
        let program = common::compiled(written);
        let plain = lower_plain(&program, &program.main).unwrap().module;
        let checked = lower_plain_as(&program, &program.main, Whole::Checked).unwrap().module;
        assert_eq!(tanda_ir::print(&plain), tanda_ir::print(&checked));
    });
}
