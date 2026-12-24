//! Says whether this crate is optimized, because that decides how much stack a call needs. Rust has no `cfg` for it: `debug_assertions` is
//! about something else, and a profile can have one without the other.
fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(not_optimized)");
    if std::env::var("OPT_LEVEL").is_ok_and(|level| level == "0") {
        println!("cargo::rustc-cfg=not_optimized");
    }
}
