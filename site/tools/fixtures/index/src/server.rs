use crate::config::load_config;
pub fn start() -> String { load_config("server") }
pub fn restart() -> String { load_config("restart") }
