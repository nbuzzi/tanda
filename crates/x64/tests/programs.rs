//! The examples of the IR as machine code, with the conventions of both systems.
mod common;
use common::{machine, SYSTEMS};
use tanda_ir::text::parse;
use tanda_ir::toy;

#[test]
fn every_example_does_what_it_says() {
    for (name, text) in toy::PROGRAMS {
        let module = parse(text).unwrap();
        for system in SYSTEMS {
            let machine = machine(&module, system).unwrap_or_else(|e| panic!("{name}, {system:?}: {e}"));
            let mut call = |context: &mut toy::Context, func: u32, args: &[u64]| {
                Ok(machine.call(&module, std::ptr::from_mut(context).cast(), func, args))
            };
            toy::check(&module, text, &mut call).unwrap_or_else(|e| panic!("{name}, {system:?}: {e}"));
        }
    }
}
