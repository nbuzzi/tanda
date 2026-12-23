use std::hint::black_box;

fn main() {
    let mut x: i64 = black_box(42);
    let mut even = 0;
    for _ in 0..5_000_000 {
        x = x * 16807 % 2147483647;
        if x % 2 == 0 {
            even += 1;
        }
    }
    println!("{x} {even}");
}
