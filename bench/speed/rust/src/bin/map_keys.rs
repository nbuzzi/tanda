use std::collections::HashMap;

fn main() {
    let mut map = HashMap::new();
    for i in 0..1_000_000i64 {
        map.insert(format!("key{i}"), i);
    }
    let mut total = 0;
    for i in 0..1_000_000i64 {
        total += map[&format!("key{i}")];
    }
    println!("{} {total}", map.len());
}
