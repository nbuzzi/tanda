//! Runs one program and measures it: `measure OUT PROGRAM [ARGUMENTS]`. The output of the program goes to the file OUT. Writes one line:
//! wall time, user time and system time in microseconds, peak memory in KiB, and the exit code (128 and the signal when it was killed).
//!
//! It is a program of its own because Linux counts the memory of the process that starts another one as memory of the new one, up to the
//! moment where it becomes the new program. Started from Python, nothing could measure less than Python itself. Started from here, the
//! floor is this small program.
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, ExitStatus, Stdio};
use std::time::Instant;

/// `struct rusage` of 64-bit Linux
#[repr(C)]
#[derive(Default)]
struct Usage {
    user: [i64; 2],
    system: [i64; 2],
    peak: i64,
    rest: [i64; 13],
}

extern "C" {
    fn wait4(pid: i32, status: *mut i32, options: i32, usage: *mut Usage) -> i32;
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out, program, rest @ ..] = &args[..] else { panic!("measure OUT PROGRAM [ARGUMENTS]") };
    let out = std::fs::File::create(out).expect("the file for the output");
    let mut command = Command::new(program);
    command.arg0(program).args(rest).stdin(Stdio::null()).stdout(out);
    let start = Instant::now();
    let child = command.spawn().expect("the program does not start");
    let (mut status, mut usage) = (0, Usage::default());
    // SAFETY: both pointers are valid for the whole call, and Usage has the size and layout of the structure on 64-bit Linux.
    let pid = unsafe { wait4(child.id() as i32, &mut status, 0, &mut usage) };
    let wall = start.elapsed().as_micros();
    assert_eq!(pid, child.id() as i32, "wait4 failed");
    let status = ExitStatus::from_raw(status);
    let code = status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0));
    let micros = |t: [i64; 2]| t[0] * 1_000_000 + t[1];
    println!("{wall} {} {} {} {code}", micros(usage.user), micros(usage.system), usage.peak);
}
