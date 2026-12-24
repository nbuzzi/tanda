//! Writes the random module of a seed and a size, as tests name them: `cargo run -p tanda-ir --example random -- 17 20`
fn main() {
    let mut numbers = std::env::args().skip(1).map(|n| n.parse::<u64>());
    let (Some(Ok(seed)), Some(Ok(size))) = (numbers.next(), numbers.next()) else {
        eprintln!("usage: random SEED SIZE");
        std::process::exit(2);
    };
    let made = tanda_ir::random::module(seed, size as usize);
    print!("{}", tanda_ir::print(&made.module));
    made.args.iter().for_each(|args| println!("; f0({})", args.iter().map(|x| format!("{x:#x}")).collect::<Vec<_>>().join(", ")));
}
