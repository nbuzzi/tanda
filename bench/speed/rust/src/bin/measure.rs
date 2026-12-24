//! Runs one program and measures it: `measure OUT PROGRAM [ARGUMENTS]`. The output of the program goes to the file OUT. Writes one line:
//! wall time and processor time in microseconds, peak memory in KiB, and the exit code (on Linux 128 and the signal when it was killed).
//!
//! It is a program of its own because Linux counts the memory of the process that starts another one as memory of the new one, up to the
//! moment where it becomes the new program. Started from Python, nothing could measure less than Python itself. Started from here, the
//! floor is this small program. Windows has no such floor, but Python cannot ask it for these numbers without libraries.
use std::process::{Command, Stdio};
use std::time::Instant;

struct Used {
    wall: u128,
    cpu: u128,
    peak: u64,
    code: i32,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out, program, rest @ ..] = &args[..] else { panic!("measure OUT PROGRAM [ARGUMENTS]") };
    let out = std::fs::File::create(out).expect("the file for the output");
    let mut command = Command::new(program);
    command.args(rest).stdin(Stdio::null()).stdout(out);
    let Used { wall, cpu, peak, code } = system::run(command);
    println!("{wall} {cpu} {peak} {code}");
}

#[cfg(target_os = "linux")]
mod system {
    use super::{Command, Instant, Used};
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;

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

    pub fn run(mut command: Command) -> Used {
        let start = Instant::now();
        let child = command.spawn().expect("the program does not start");
        let (mut status, mut usage) = (0, Usage::default());
        // SAFETY: both pointers are valid for the whole call, and Usage has the size and layout of the structure on 64-bit Linux.
        let pid = unsafe { wait4(child.id() as i32, &mut status, 0, &mut usage) };
        let wall = start.elapsed().as_micros();
        assert_eq!(pid, child.id() as i32, "wait4 failed");
        let status = ExitStatus::from_raw(status);
        let code = status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0));
        let micros = |t: [i64; 2]| (t[0] * 1_000_000 + t[1]) as u128;
        Used { wall, cpu: micros(usage.user) + micros(usage.system), peak: usage.peak as u64, code }
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
mod system {
    use super::{Command, Instant, Used};
    use std::arch::x86_64::_rdtsc;
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::os::windows::io::AsRawHandle;
    use std::ptr::{null, null_mut};

    type Handle = *mut c_void;

    /// `PROCESS_MEMORY_COUNTERS`
    #[repr(C)]
    struct Memory {
        size: u32,
        faults: u32,
        peak_working_set: usize,
        rest: [usize; 7],
    }

    /// `JOBOBJECT_BASIC_ACCOUNTING_INFORMATION`
    #[repr(C)]
    struct Accounting {
        times: [i64; 4],
        faults: u32,
        processes: u32,
        active: u32,
        terminated: u32,
    }

    /// `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`
    #[repr(C)]
    struct Limits {
        times: [i64; 2],
        flags: u32,
        working_set: [usize; 2],
        active: u32,
        affinity: usize,
        classes: [u32; 2],
        io: [u64; 6],
        memory: [usize; 4],
    }

    const ACCOUNTING: i32 = 1;
    const EXTENDED_LIMITS: i32 = 9;
    const KILL_ON_JOB_CLOSE: u32 = 0x2000;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> Handle;
        fn SetInformationJobObject(job: Handle, class: i32, data: *const c_void, size: u32) -> i32;
        fn QueryInformationJobObject(job: Handle, class: i32, data: *mut c_void, size: u32, used: *mut u32) -> i32;
        fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
        fn GetCurrentProcess() -> Handle;
        fn QueryProcessCycleTime(process: Handle, cycles: *mut u64) -> i32;
        fn K32GetProcessMemoryInfo(process: Handle, memory: *mut Memory, size: u32) -> i32;
    }

    /// The times that Windows keeps for a process grow in steps of 1/64 second, too coarse for most programs here. It also counts the cycles
    /// of the processor, exactly, at the constant rate of the counter that `rdtsc` reads. That rate comes from the time of the run itself.
    pub fn run(mut command: Command) -> Used {
        // SAFETY: all pointers are valid for their calls, the structures have the size and layout of Windows x64, and `rdtsc` is there on every x86-64.
        unsafe {
            // This process and all that it starts are in one job, which ends them all when this process is stopped.
            let job = CreateJobObjectW(null(), null());
            let mut limits: Limits = zeroed();
            limits.flags = KILL_ON_JOB_CLOSE;
            let set = SetInformationJobObject(job, EXTENDED_LIMITS, (&raw const limits).cast(), size_of::<Limits>() as u32);
            assert!(set != 0 && AssignProcessToJobObject(job, GetCurrentProcess()) != 0, "the job for the program: {}", std::io::Error::last_os_error());

            let (start, first) = (Instant::now(), _rdtsc());
            let mut child = command.spawn().expect("the program does not start");
            let status = child.wait().expect("waiting for the program");
            let (wall, ticks) = (start.elapsed(), _rdtsc() - first);

            let process = child.as_raw_handle();
            let (mut cycles, mut memory, mut all) = (0, zeroed::<Memory>(), zeroed::<Accounting>());
            memory.size = size_of::<Memory>() as u32;
            assert!(QueryProcessCycleTime(process, &mut cycles) != 0, "no processor time");
            assert!(K32GetProcessMemoryInfo(process, &mut memory, memory.size) != 0, "no peak memory");
            assert!(QueryInformationJobObject(job, ACCOUNTING, (&raw mut all).cast(), size_of::<Accounting>() as u32, null_mut()) != 0, "no accounting");
            // What another process did would be missing in the time and in the memory: better no number than a wrong one.
            // (The Python of the Microsoft Store gets a job of its own and is not seen here; its numbers come from its process like the others.)
            assert!(all.processes <= 2, "the program started other processes, such as a launcher that starts the real one");
            Used {
                wall: wall.as_micros(),
                cpu: (cycles as f64 / ticks as f64 * wall.as_micros() as f64) as u128,
                peak: memory.peak_working_set as u64 / 1024,
                code: status.code().unwrap_or(-1),
            }
        }
    }
}
