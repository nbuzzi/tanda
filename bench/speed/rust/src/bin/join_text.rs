use std::fmt::Write;

fn main() {
    let mut text = String::new();
    for i in 0..1_000_000i64 {
        if i > 0 {
            text.push('\n');
        }
        write!(text, "item {i}: {}", i * 3).unwrap();
    }
    println!("{} {}", text.chars().count(), &text[text.len() - 12..]);
}
