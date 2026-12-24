//! Compiled code, run in this process with the small runtime of `ir::fake`.
#![cfg(target_arch = "x86_64")]
mod common;
use common::*;
use tanda_ir::fake::{self, Fake};
use tanda_ir::*;

#[test]
fn programs_give_what_they_say() {
    for (name, text) in fake::PROGRAMS {
        let mut module = parse(text).unwrap_or_else(|e| panic!("{name}: {e}"));
        export_all(&mut module);
        verify(&module).unwrap();
        let loaded = Loaded::new(tanda_x64::compile(&module));
        for case in fake::cases(text).unwrap() {
            let mut fake = Fake::new(&module, 1_000_000);
            let context = fake.context();
            let results = unsafe { loaded.call(&module, context, case.func as usize, &case.args) };
            assert_eq!(results, case.results, "{name} {case:?}: {:?}", fake.error());
            assert_eq!((1_000_000 - fake.left(), fake.live()), (case.steps, 0), "{name} {case:?}: steps, and blocks that are left");
            assert_eq!(*fake.word(abi::DEPTH), 1000, "{name}");
        }
    }
}
