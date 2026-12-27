//! How many instructions the code of a program executes, and where: `cargo run --release -p tanda-native --example count -- FILE [CODE]`.
//! It needs no other tool, and says the same on a busy computer. What the runtime does is not in the numbers. With `CODE`, the bytes go to that file and
//! to `CODE.txt`, for each instruction that ran, its place and how often.
#[cfg(target_arch = "x86_64")]
#[path = "../../x64/tests/common/mod.rs"]
mod common;

#[cfg(target_arch = "x86_64")]
fn main() {
    let deep = std::thread::Builder::new().stack_size(1 << 28).spawn(work).unwrap();
    deep.join().unwrap();
}

#[cfg(target_arch = "x86_64")]
fn work() {
    let mut args = std::env::args().skip(1);
    let source = std::fs::read_to_string(args.next().expect("a program")).unwrap().replace("\r\n", "\n");
    let program = tanda_check::check(&tanda_syntax::parse(&source).unwrap(), &source).unwrap();
    let mut lowered = tanda_lower::lower(&program, &program.main).unwrap();
    let limits = tanda_rt::Limits { seconds: 100_000, ..Default::default() };
    let options = tanda_native::improve(&mut lowered.module, limits.depth);
    let module = &lowered.module;
    let image = tanda_x64::compile_with(module, options);
    let host = tanda_host::LocalHost::new(tanda_host::Options::default()).unwrap();
    let checks = tanda_rt::Checks { keep: false, fail_at: None };
    let mut run = tanda_rt::Run::new(module, &lowered.tables, &host, &limits, &checks);
    let loaded = common::Loaded::new(image);
    let context = run.context();
    let (results, counts) =
        common::count::count(loaded.code(), loaded.image.code.len(), || unsafe { loaded.call(module, context, 0, &[]) });
    let ty = lowered.tables.types.find(&program.main.result).unwrap();
    println!("{:?}", run.end(results[0], ty));
    println!("{} instructions, {} bytes", counts.iter().sum::<u64>(), loaded.image.code.len());
    let mut from: Vec<(u32, usize)> = loaded.image.funcs.iter().copied().zip(0..).collect();
    from.sort_unstable();
    for (i, (at, f)) in from.iter().enumerate() {
        let to = from.get(i + 1).map_or(counts.len(), |n| n.0 as usize);
        println!("{:>12} {}", counts[*at as usize..to].iter().sum::<u64>(), module.funcs[*f].name);
    }
    if let Some(file) = args.next() {
        std::fs::write(&file, &loaded.image.code).unwrap();
        let mut text = String::new();
        for (at, n) in counts.iter().enumerate() {
            text += &loaded
                .image
                .marks_at(module, at as u32)
                .lines()
                .filter(|l| !l.is_empty())
                .map(|l| format!("# {at:x} {l}\n"))
                .collect::<String>();
            if *n > 0 {
                text += &format!("{at:x} {n}\n");
            }
        }
        std::fs::write(file.clone() + ".txt", text).unwrap();
        std::fs::write(file + ".ir", tanda_ir::print(module)).unwrap();
    }
}

#[cfg(not(target_arch = "x86_64"))]
fn main() {
    println!("only for x86-64");
}
