use crate::config::load_config;
pub fn load_config_twice() -> usize { load_config("report").len() }
