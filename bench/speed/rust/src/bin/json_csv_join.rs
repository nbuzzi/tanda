use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::{error::Error, fs};

#[derive(Deserialize)]
struct Customer {
    id: i64,
    country: String,
}

#[derive(Deserialize)]
struct Order {
    customer: i64,
    cents: i64,
}

fn main() -> Result<(), Box<dyn Error>> {
    let customers: Vec<Customer> = serde_json::from_str(&fs::read_to_string("customers.json")?)?;
    let country: HashMap<i64, &str> = customers.iter().map(|c| (c.id, c.country.as_str())).collect();
    let mut totals: BTreeMap<&str, i64> = BTreeMap::new();
    let mut unknown = 0;
    for order in csv::Reader::from_path("orders.csv")?.deserialize() {
        let order: Order = order?;
        match country.get(&order.customer) {
            Some(name) => *totals.entry(name).or_default() += order.cents,
            None => unknown += 1,
        }
    }
    for (name, cents) in totals {
        println!("{name} {cents}");
    }
    println!("unknown {unknown}");
    Ok(())
}
