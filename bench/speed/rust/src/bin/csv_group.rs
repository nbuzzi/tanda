use serde::Deserialize;
use std::{collections::HashMap, error::Error};

#[derive(Deserialize)]
struct Sale {
    region: String,
    units: i64,
    price: f64,
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut groups: HashMap<String, (usize, i64, f64)> = HashMap::new();
    for sale in csv::Reader::from_path("sales.csv")?.deserialize() {
        let sale: Sale = sale?;
        let group = groups.entry(sale.region).or_default();
        group.0 += 1;
        group.1 += sale.units;
        group.2 += sale.units as f64 * sale.price;
    }
    let mut rows: Vec<_> = groups.into_iter().collect();
    rows.sort_by(|a, b| b.1 .2.total_cmp(&a.1 .2));
    for (region, (count, units, revenue)) in rows {
        println!("{region} {count} {units} {revenue:.2}");
    }
    Ok(())
}
