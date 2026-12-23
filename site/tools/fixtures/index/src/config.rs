pub fn load_config(name: &str) -> String { format!("{name}.toml") }
#[test]
fn loads() { assert_eq!(load_config("a"), "a.toml"); }
