fn main() {
    let steps: i64 = std::env::args().nth(1).unwrap().parse().unwrap();
    let mut x: i64 = 42;
    let mut even = 0;
    for _ in 0..steps {
        x = x * 16807 % 2147483647;
        if x % 2 == 0 {
            even += 1;
        }
    }
    println!("{x} {even}");
}
