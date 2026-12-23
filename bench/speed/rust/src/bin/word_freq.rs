use std::cmp::Reverse;
use std::collections::HashMap;

fn main() -> std::io::Result<()> {
    let text = std::fs::read_to_string("book.txt")?.to_lowercase();
    let mut count: HashMap<&str, usize> = HashMap::new();
    for word in text.split_whitespace() {
        *count.entry(word).or_default() += 1;
    }
    let mut words: Vec<_> = count.into_iter().collect();
    words.sort_unstable_by_key(|&(word, n)| (Reverse(n), word));
    for (word, n) in words.iter().take(20) {
        println!("{word} {n}");
    }
    Ok(())
}
