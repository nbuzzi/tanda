//! How much memory the module may use: a stack for what is nested as deep as the limits allow, and all of it at most 1 GB.
fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_FAMILY").is_ok_and(|family| family == "wasm") {
        println!("cargo::rustc-link-arg-cdylib=-zstack-size={}", 8 << 20);
        println!("cargo::rustc-link-arg-cdylib=--max-memory={}", 1 << 30);
    }
}
