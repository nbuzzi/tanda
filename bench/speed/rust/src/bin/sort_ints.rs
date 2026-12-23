fn main() {
    let mut numbers: Vec<i64> = (0..1_000_000).map(|i| i * i % 1_000_003 * 617 % 999_983).collect();
    numbers.sort();
    println!("{} {} {}", numbers[0], numbers[500_000], numbers[numbers.len() - 1]);
}
