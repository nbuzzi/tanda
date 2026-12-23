use crate::config::load_config;
pub fn work() -> String { load_config("jobs") }
