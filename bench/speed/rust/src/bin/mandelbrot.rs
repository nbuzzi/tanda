fn steps(cr: f64, ci: f64) -> i64 {
    let (mut r, mut i) = (0.0, 0.0);
    for n in 0..100 {
        let (rr, ii) = (r * r, i * i);
        if rr + ii > 4.0 {
            return n;
        }
        i = 2.0 * r * i + ci;
        r = rr - ii + cr;
    }
    100
}

fn main() {
    let size: i64 = std::env::args().nth(1).unwrap().parse().unwrap();
    let mut total = 0;
    for y in 0..size {
        for x in 0..size {
            total += steps(3.0 * x as f64 / size as f64 - 2.0, 2.0 * y as f64 / size as f64 - 1.0);
        }
    }
    println!("{total}");
}
