//! look FILE.tanda OUT     writes OUT.ir, OUT.bin (the machine code) and OUT.marks (offset, name of function or block)
//! look FILE.tanda         how long each part of compiling takes
use std::time::Instant;

fn main() {
    let work = || {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let text = std::fs::read_to_string(&args[0]).unwrap();
        let mut last = Instant::now();
        let mut times = vec![];
        let mut lap = |what: &'static str| {
            times.push((what, last.elapsed().as_secs_f64() * 1e3));
            last = Instant::now();
        };
        let tree = tanda_syntax::parse(&text).unwrap_or_else(|e| panic!("{e:?}"));
        lap("parse");
        let program = tanda_check::check(&tree, &text).unwrap_or_else(|e| panic!("{e:?}"));
        lap("check");
        let module = tanda_lower::lower(&program, &program.main).unwrap().module;
        lap("lower");
        let image = tanda_x64::compile(&module);
        lap("x64");
        if let Some(out) = args.get(1) {
            std::fs::write(format!("{out}.ir"), tanda_ir::print(&module)).unwrap();
            std::fs::write(format!("{out}.bin"), &image.code).unwrap();
            let mut marks = String::new();
            for (i, blocks) in image.blocks.iter().enumerate() {
                marks += &format!("{} f{i} {}\n", image.funcs[i], module.funcs[i].name.escape_debug());
                for (at, b) in blocks {
                    marks += &format!("{at} f{i} b{b}\n");
                }
            }
            std::fs::write(format!("{out}.marks"), marks).unwrap();
        } else {
            let values: usize = module.funcs.iter().map(|f| f.kinds.len()).max().unwrap_or(0);
            let blocks: usize = module.funcs.iter().map(|f| f.blocks.len()).max().unwrap_or(0);
            let all: Vec<String> = times.iter().map(|(w, t)| format!("{w} {t:.1} ms")).collect();
            println!("{}; {} bytes of code, largest function {values} values {blocks} blocks", all.join(", "), image.code.len());
        }
    };
    std::thread::Builder::new().stack_size(1 << 30).spawn(work).unwrap().join().unwrap();
}
