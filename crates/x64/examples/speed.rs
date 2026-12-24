//! Four programs as machine code: `cargo run --release -p tanda-x64 --example speed`. They are written by hand in the IR, as `lower` would
//! make them, and do the same work as those of the same name in `bench/speed/tanda`.
#[path = "../tests/common/mod.rs"]
mod common;
use common::Loaded;
use std::time::Instant;
use tanda_ir::fake::Fake;

const PROGRAMS: [(&str, &str, u64); 4] = [
    ("fib(30)", include_str!("../tests/programs/fib.ir"), 30),
    ("int_loop, 5 million turns", include_str!("../tests/programs/int_loop.ir"), 5_000_000),
    ("mandelbrot, 300 x 300", include_str!("../tests/programs/mandelbrot.ir"), 300),
    ("nbody, 20,000 turns", include_str!("../tests/programs/nbody.ir"), 20_000),
];

fn main() {
    for (name, text, n) in PROGRAMS {
        let module = tanda_ir::parse(text).unwrap();
        let start = Instant::now();
        let image = tanda_x64::compile(&module);
        let compiled = start.elapsed();
        let size = image.code.len();
        let loaded = Loaded::new(image);
        let mut best = f64::MAX;
        let mut results = Vec::new();
        for _ in 0..10 {
            let mut fake = Fake::new(&module, i64::MAX);
            let mut args = vec![n];
            if module.funcs[0].params.len() == 2 {
                args.push(fake.list(0, &common::bodies()));
            }
            let start = Instant::now();
            results = unsafe { loaded.call(&module, fake.context(), 0, &args) };
            best = best.min(start.elapsed().as_secs_f64());
        }
        println!("{name}: {:.2} ms, {size} bytes of code in {:.0} us, {results:x?}", best * 1e3, compiled.as_secs_f64() * 1e6);
    }
}
