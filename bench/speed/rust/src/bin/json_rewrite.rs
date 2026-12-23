use serde_json::Value;
use std::{error::Error, fs};

fn main() -> Result<(), Box<dyn Error>> {
    let mut users: Vec<Value> = serde_json::from_str(&fs::read_to_string("users.json")?)?;
    for user in &mut users {
        if user["score"].as_i64().ok_or("score is not a whole number")? < 10 {
            user["active"] = false.into();
        }
        user["checked"] = true.into();
    }
    fs::write("out.json", serde_json::to_string(&users)?)?;
    println!("{}", users.len());
    Ok(())
}
