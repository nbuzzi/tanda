//! A library whose own code runs while it is loaded: it makes the file `in` in the folder GATE, and waits there for the file `out`.
use std::path::Path;

extern "C" fn begin() {
    let gate = Path::new(env!("GATE"));
    std::fs::write(gate.join("in"), "").unwrap();
    // It ends by itself when a test has failed.
    for _ in 0..6000 {
        if gate.join("out").exists() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[used]
#[cfg_attr(windows, link_section = ".CRT$XCU")]
#[cfg_attr(target_os = "linux", link_section = ".init_array")]
#[cfg_attr(target_os = "macos", link_section = "__DATA,__mod_init_func")]
static BEGIN: extern "C" fn() = begin;

#[no_mangle]
pub extern "C" fn same(x: u64) -> u64 {
    x
}
