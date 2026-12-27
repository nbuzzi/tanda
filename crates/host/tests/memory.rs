//! What is refused because of its size takes no memory before. Alone in its process, because the system counts for all of it.
#![cfg(target_os = "linux")]
use std::sync::Arc;
use tanda_core::{Host, Value};
use tanda_host::{LocalHost, Options};

/// The most kilobytes of this process that were ever in memory
fn most() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|line| line.starts_with("VmHWM:")).unwrap();
    line.split_whitespace().nth(1).unwrap().parse().unwrap()
}

#[test]
fn a_sound_that_is_too_much_is_not_made() {
    let dir = tempfile::tempdir().unwrap();
    let host = LocalHost::new(Options { root: dir.path().into(), ..Options::default() }).unwrap();
    // Four days with 100 samples a second and 8 bits. As a sound it has twice as many bytes.
    let samples = 40_000_000_u32;
    let mut file = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x64\0\0\0\x64\0\0\0\x01\0\x08\0data".to_vec();
    file.extend(samples.to_le_bytes());
    file.resize(file.len() + samples as usize, 128);
    let file = [Value::Bytes(Arc::new(file))];
    let before = most();
    let error = host.call("sound", &file, &[]).unwrap_err();
    assert_eq!(error.code, "R009");
    assert!(most() < before + 20_000, "{before} KB before, and {} KB at the most", most());
}
