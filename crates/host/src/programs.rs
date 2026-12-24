//! Ending a program together with everything that it started.
//!
//! On Windows a job object holds them, and the system ends what is in it when the last handle of the job goes away, so also when this process
//! is killed. Linux has nothing like that. There, a small process is made by `fork` before the first program: it waits for the end of a pipe,
//! which comes when this process is gone, however it went, and then ends the programs that were noted. It has no part in anything else.
//! What belongs to a program is found by its parents, its session, and a mark in its variables: the mark is still there when a program went
//! into a session of its own and its parent has ended. Only one that also clears its variables gets away.
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Mutex, MutexGuard};

/// What one run has started. Dropping it ends all of them.
#[derive(Debug, Default)]
pub struct Programs {
    stopped: AtomicBool,
    groups: Mutex<Vec<Group>>,
}

/// The variable with the mark that all have that belong together
#[cfg(target_os = "linux")]
const MARK: &str = "TANDA_TREE";

/// Marks a program that will be started, and all that it starts. The number is for `watch_tree` and `end_tree`. Does nothing where the system
/// knows by itself what belongs together, or cannot tell.
pub fn mark_tree(command: &mut Command) -> u64 {
    #[cfg(target_os = "linux")]
    {
        use std::hash::{BuildHasher, Hasher};
        // Not a secret: it only has to be another one each time.
        let mark = std::hash::RandomState::new().build_hasher().finish().max(1);
        command.env(MARK, format!("{mark:016x}"));
        mark
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = command;
        0
    }
}

/// With more than this, those that ended and left nothing running are forgotten.
const MANY: usize = 256;

impl Programs {
    /// Ends all programs, also what they left running. Those that are started later end at once.
    pub fn stop(&self) {
        self.stopped.store(true, SeqCst);
        self.end_groups();
    }

    /// Ends what is still running. Others may be started later.
    pub fn end_groups(&self) {
        let groups = std::mem::take(&mut *self.groups());
        groups.iter().for_each(Group::kill);
    }

    pub fn stopped(&self) -> bool {
        self.stopped.load(SeqCst)
    }

    /// `mark` is that of `mark_tree`.
    pub(crate) fn add(&self, child: &Child, mark: u64) {
        let group = Group::of(child, mark, true);
        let mut groups = self.groups();
        if self.stopped() {
            group.kill();
        } else {
            if groups.len() >= MANY {
                forget_ended(&mut groups);
            }
            groups.push(group);
        }
    }

    /// Ends this one, with what it started.
    pub(crate) fn end(&self, child: &Child) {
        let mut groups = self.groups();
        if let Some(at) = groups.iter().position(|g| g.id == child.id()) {
            groups.remove(at).kill();
        }
    }

    fn groups(&self) -> MutexGuard<'_, Vec<Group>> {
        self.groups.lock().unwrap_or_else(|broken| broken.into_inner())
    }
}

impl Drop for Programs {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Has a program of `Programs` ended? It stays noted by the system until its group ends, so that its number cannot belong to another one.
#[cfg(unix)]
pub(crate) fn ended(child: &mut Child) -> std::io::Result<Option<i64>> {
    // SAFETY: `info` is only written by the call, and zero is a value of it.
    unsafe {
        let mut info: libc::siginfo_t = std::mem::zeroed();
        if libc::waitid(libc::P_PID, child.id() as libc::id_t, &mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        if info.si_pid() == 0 {
            return Ok(None);
        }
        let number = i64::from(info.si_status());
        Ok(Some(if info.si_code == libc::CLD_EXITED { number } else { 128 + number }))
    }
}
#[cfg(not(unix))]
pub(crate) fn ended(child: &mut Child) -> std::io::Result<Option<i64>> {
    Ok(child.try_wait()?.map(|status| crate::exec::code(&status)))
}

/// A program and everything that it started. On Unix the program leads a session.
#[cfg(unix)]
#[derive(Debug)]
pub(crate) struct Group {
    id: u32,
    mark: u64,
    /// It is noted by the watcher, and nobody has waited for it yet.
    held: bool,
}

#[cfg(unix)]
impl Group {
    pub fn of(child: &Child, mark: u64, held: bool) -> Group {
        if held {
            watch_tree(child.id(), mark, true);
        }
        Group { id: child.id(), mark, held }
    }

    pub fn kill(&self) {
        if !self.held {
            // SAFETY: only sends a signal. The child was not waited for, so its number cannot belong to another program.
            unsafe { libc::kill(-(self.id as i32), libc::SIGKILL) };
            return;
        }
        end_tree(self.id, self.mark);
        // SAFETY: waits for a child of ours that was killed. Only a moment: one that hangs in the system stays with the system.
        for _ in 0..200 {
            if unsafe { libc::waitpid(self.id as i32, std::ptr::null_mut(), libc::WNOHANG) } != 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        watch_tree(self.id, self.mark, false);
    }
}

/// Ended leaders are kept until here, because their number names what they left running.
#[cfg(target_os = "linux")]
fn forget_ended(groups: &mut Vec<Group>) {
    let (mut busy, mut marks) = (std::collections::HashSet::new(), std::collections::HashSet::new());
    linux::each(|p| {
        if !p.dead {
            busy.extend([p.id, p.parent, p.group, p.session]);
            linux::marks(p.id, |mark| marks.insert(mark));
        }
    });
    groups.retain(|group| {
        let keep = busy.contains(&(group.id as i32)) || marks.contains(&group.mark);
        if !keep {
            group.kill();
        }
        keep
    });
}
#[cfg(all(unix, not(target_os = "linux")))]
fn forget_ended(_: &mut Vec<Group>) {}
#[cfg(windows)]
fn forget_ended(groups: &mut Vec<Group>) {
    groups.retain(Group::busy);
}

/// Ends the program with this number, all that belong to its session or its group or have its mark, and all that they started. The caller makes sure that the
/// number is still that of the program: it has not waited for it.
#[cfg(target_os = "linux")]
pub fn end_tree(leader: u32, mark: u64) {
    linux::end(&[(leader as i32, mark)]);
}
#[cfg(all(unix, not(target_os = "linux")))]
pub fn end_tree(leader: u32, _: u64) {
    // SAFETY: only sends signals.
    unsafe {
        libc::kill(-(leader as i32), libc::SIGKILL);
        libc::kill(leader as i32, libc::SIGKILL);
    }
}
#[cfg(not(unix))]
pub fn end_tree(_: u32, _: u64) {}

/// Notes a leader of a session, or forgets it: when this process ends without ending it, somebody else does. Only on Linux.
#[cfg(target_os = "linux")]
pub fn watch_tree(leader: u32, mark: u64, on: bool) {
    linux::note(if on { leader as i32 } else { -(leader as i32) }, mark);
}
#[cfg(not(target_os = "linux"))]
pub fn watch_tree(_: u32, _: u64, _: bool) {}

/// A part of this runs after `fork` in a process that had several threads. Only system calls are allowed there: nothing here takes memory or
/// a lock.
#[cfg(target_os = "linux")]
mod linux {
    use std::sync::OnceLock;

    /// A set of numbers of processes. What does not fit is ended and not remembered.
    struct Set {
        items: [i32; 4096],
        len: usize,
    }

    impl Set {
        fn has(&self, id: i32) -> bool {
            self.items[..self.len].contains(&id)
        }
        fn add(&mut self, id: i32) -> bool {
            if self.has(id) || self.len == self.items.len() {
                return false;
            }
            self.items[self.len] = id;
            self.len += 1;
            true
        }
    }

    pub struct Process {
        pub id: i32,
        pub parent: i32,
        pub group: i32,
        pub session: i32,
        pub dead: bool,
    }

    /// Each leader with its mark
    pub fn end(leaders: &[(i32, u64)]) {
        let mut set = Set { items: [0; 4096], len: 0 };
        for (leader, _) in leaders.iter().filter(|(id, _)| *id > 1) {
            set.add(*leader);
        }
        let own = std::process::id() as i32;
        let ours = |set: &Set, p: &Process| {
            let known = |n: &i32| set.has(*n);
            let marked = || marks(p.id, |mark| leaders.iter().any(|(_, m)| *m == mark));
            p.id != own && p.id > 1 && ([p.id, p.parent, p.group, p.session].iter().any(known) || !p.dead && marked())
        };
        // First all of them are found, because who loses its parent cannot be recognized any more.
        let mut more = true;
        while more {
            more = false;
            each(|p| more |= !set.has(p.id) && ours(&set, p) && set.add(p.id));
        }
        // Then they are ended, again and again while one of them was faster.
        for _ in 0..50 {
            let mut left = false;
            each(|p| {
                if ours(&set, p) && !p.dead {
                    set.add(p.id);
                    left = true;
                    // SAFETY: only sends a signal.
                    unsafe { libc::kill(p.id, libc::SIGKILL) };
                }
            });
            if !left {
                return;
            }
            // SAFETY: only waits.
            unsafe { libc::usleep(2000) };
        }
    }

    /// Whether `fits` says yes to the mark in the variables that this process was started with. Those of other users cannot be read.
    pub fn marks(id: i32, mut fits: impl FnMut(u64) -> bool) -> bool {
        const NAME: &[u8] = b"TANDA_TREE=";
        // SAFETY: the buffer is as long as the call is told.
        unsafe {
            let Some(file) = open(id, b"/environ") else { return false };
            let mut buffer = [0u8; 4096];
            // How much of a variable was seen, and whether it can still be ours
            let (mut at, mut good, mut mark, mut found) = (0, true, 0u64, false);
            while !found {
                let got = libc::read(file, buffer.as_mut_ptr().cast(), buffer.len());
                let Some(part) = usize::try_from(got).ok().filter(|n| *n > 0).and_then(|n| buffer.get(..n)) else { break };
                for byte in part {
                    if *byte == 0 {
                        found |= good && at == NAME.len() + 16 && fits(mark);
                        (at, good, mark) = (0, true, 0);
                        continue;
                    }
                    if good {
                        match (NAME.get(at), (*byte as char).to_digit(16)) {
                            (Some(letter), _) => good = letter == byte,
                            (None, Some(digit)) => mark = mark << 4 | u64::from(digit),
                            _ => good = false,
                        }
                    }
                    at += 1;
                }
            }
            libc::close(file);
            found
        }
    }

    /// Opens a file of a process.
    unsafe fn open(id: i32, name: &[u8]) -> Option<i32> {
        let mut path = [0u8; 32];
        path[..6].copy_from_slice(b"/proc/");
        let (mut digits, mut n, mut rest) = ([0u8; 10], 0, id);
        while rest > 0 {
            digits[n] = b'0' + (rest % 10) as u8;
            (n, rest) = (n + 1, rest / 10);
        }
        for i in 0..n {
            path[6 + i] = digits[n - 1 - i];
        }
        path[6 + n..6 + n + name.len()].copy_from_slice(name);
        let file = libc::open(path.as_ptr().cast(), libc::O_RDONLY | libc::O_CLOEXEC);
        (file >= 0).then_some(file)
    }

    /// All processes of the system.
    pub fn each(mut f: impl FnMut(&Process)) {
        // SAFETY: the buffers are as long as the calls are told, and the records are read as the system documents them.
        unsafe {
            let folder = libc::open(c"/proc".as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC);
            if folder < 0 {
                return;
            }
            let mut buffer = [0u8; 8192];
            loop {
                let got = libc::syscall(libc::SYS_getdents64, folder, buffer.as_mut_ptr(), buffer.len());
                if got <= 0 {
                    break;
                }
                let mut at = 0;
                while at + 19 < got as usize {
                    let length = u16::from_ne_bytes([buffer[at + 16], buffer[at + 17]]) as usize;
                    if length == 0 {
                        break;
                    }
                    let mut id = 0i32;
                    let digits = buffer[at + 19..].iter().take_while(|b| b.is_ascii_digit()).take(9);
                    for digit in digits {
                        id = id * 10 + i32::from(digit - b'0');
                    }
                    if id > 0 {
                        if let Some(process) = read(id) {
                            f(&process);
                        }
                    }
                    at += length;
                }
            }
            libc::close(folder);
        }
    }

    /// `/proc/42/stat`: `42 (name) S parent group session ...`, where the name may have anything in it.
    unsafe fn read(id: i32) -> Option<Process> {
        let file = open(id, b"/stat")?;
        let mut text = [0u8; 512];
        let got = libc::read(file, text.as_mut_ptr().cast(), text.len());
        libc::close(file);
        let text = text.get(..usize::try_from(got).ok()?)?;
        let after = text.iter().rposition(|b| *b == b')')? + 2;
        let mut words = text.get(after..)?.split(|b| *b == b' ');
        let dead = matches!(words.next()?, b"Z" | b"X");
        let mut number =
            || Some(words.next()?.iter().filter(|b| b.is_ascii_digit()).fold(0i32, |n, b| n.wrapping_mul(10) + i32::from(b - b'0')));
        Some(Process { id, parent: number()?, group: number()?, session: number()?, dead })
    }

    /// The number of a leader, and its mark
    const NOTE: usize = 12;

    /// The end of the pipe that the watcher reads. -1 when there is none: then only the usual end is covered.
    pub fn note(number: i32, mark: u64) {
        static PIPE: OnceLock<i32> = OnceLock::new();
        let pipe = *PIPE.get_or_init(|| start().unwrap_or(-1));
        if pipe >= 0 {
            let mut note = [0u8; NOTE];
            note[..4].copy_from_slice(&number.to_ne_bytes());
            note[4..].copy_from_slice(&mark.to_ne_bytes());
            // SAFETY: so few bytes are written whole or not at all. When the watcher is gone, SIGPIPE is ignored as in every program in Rust.
            unsafe { libc::write(pipe, note.as_ptr().cast(), NOTE) };
        }
    }

    fn start() -> Option<i32> {
        // SAFETY: the child only calls `watch`, which makes system calls and never returns.
        unsafe {
            let mut ends = [0; 2];
            if libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) != 0 {
                return None;
            }
            match libc::fork() {
                0 => watch(ends[0]),
                id => {
                    libc::close(ends[0]);
                    if id < 0 {
                        libc::close(ends[1]);
                        return None;
                    }
                    Some(ends[1])
                }
            }
        }
    }

    unsafe fn watch(pipe: i32) -> ! {
        libc::setsid();
        for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGPIPE] {
            libc::signal(signal, libc::SIG_IGN);
        }
        libc::prctl(libc::PR_SET_NAME, c"tanda-watcher".as_ptr());
        // It must not hold anything open: others wait for the end of our output.
        let pipe = {
            let low = libc::dup2(pipe, 0);
            let closed = libc::syscall(libc::SYS_close_range, 1u32, u32::MAX, 0u32) == 0;
            if !closed {
                (1..65536).for_each(|n| _ = libc::close(n));
            }
            low
        };
        let (mut leaders, mut len) = ([(0i32, 0u64); 4096], 0);
        let mut note = [0u8; NOTE];
        loop {
            match libc::read(pipe, note.as_mut_ptr().cast(), NOTE) {
                12 => {
                    let id = i32::from_ne_bytes([note[0], note[1], note[2], note[3]]);
                    let mark = u64::from_ne_bytes([note[4], note[5], note[6], note[7], note[8], note[9], note[10], note[11]]);
                    if id > 0 && len < leaders.len() {
                        leaders[len] = (id, mark);
                        len += 1;
                    } else if let Some(at) = leaders[..len].iter().position(|l| *l == (-id, mark)) {
                        len -= 1;
                        leaders[at] = leaders[len];
                    }
                }
                -1 if *libc::__errno_location() == libc::EINTR => {}
                _ => break,
            }
        }
        if len > 0 {
            end(&leaders[..len]);
        }
        libc::_exit(0)
    }
}

/// A job holds a program and everything that it starts from then on.
#[cfg(windows)]
#[derive(Debug)]
pub(crate) struct Group {
    id: u32,
    job: windows_sys::Win32::Foundation::HANDLE,
}
// SAFETY: a handle belongs to the process and not to a thread.
#[cfg(windows)]
unsafe impl Send for Group {}

#[cfg(windows)]
impl Group {
    /// `held`: the programs end when the handle is closed, also by the end of this process. Otherwise they go on.
    pub fn of(child: &Child, _: u64, held: bool) -> Group {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::*;
        // SAFETY: both handles are open, and `limits` is what this kind of information is. When it fails, because the program has ended
        // already, `kill` has nothing to do.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if !job.is_null() {
                if held {
                    let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                    let size = std::mem::size_of_val(&limits) as u32;
                    SetInformationJobObject(job, JobObjectExtendedLimitInformation, std::ptr::from_ref(&limits).cast(), size);
                }
                AssignProcessToJobObject(job, child.as_raw_handle() as _);
            }
            Group { id: child.id(), job }
        }
    }
    /// Does something run in it?
    fn busy(&self) -> bool {
        use windows_sys::Win32::System::JobObjects::*;
        // SAFETY: the handle is open, and `now` is what this kind of information is.
        unsafe {
            let mut now: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = std::mem::zeroed();
            let size = std::mem::size_of_val(&now) as u32;
            let kind = JobObjectBasicAccountingInformation;
            let known = QueryInformationJobObject(self.job, kind, std::ptr::from_mut(&mut now).cast(), size, std::ptr::null_mut());
            known == 0 || now.ActiveProcesses > 0
        }
    }
    pub fn kill(&self) {
        if !self.job.is_null() {
            // SAFETY: the handle stays open until this value is dropped.
            unsafe { windows_sys::Win32::System::JobObjects::TerminateJobObject(self.job, 1) };
        }
    }
}
#[cfg(windows)]
impl Drop for Group {
    fn drop(&mut self) {
        if !self.job.is_null() {
            // SAFETY: nobody uses the handle after this.
            unsafe { windows_sys::Win32::Foundation::CloseHandle(self.job) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    /// A shell that starts another program, says the number of that one, and waits for it.
    fn family() -> (Child, u64) {
        let mut command = if cfg!(windows) {
            let mut c = Command::new("powershell");
            let second = "Start-Process ping -ArgumentList '-n 60 127.0.0.1' -WindowStyle Hidden -PassThru";
            c.args(["-NoProfile", "-Command", &format!("({second}).Id; Start-Sleep 60")]);
            c
        } else {
            let mut c = Command::new("sh");
            // The second one is in a session of its own, as a program does that wants to stay.
            c.args(["-c", "setsid sleep 60 >/dev/null & echo $!; wait"]);
            c
        };
        #[cfg(unix)]
        // SAFETY: only a system call.
        unsafe {
            std::os::unix::process::CommandExt::pre_exec(&mut command, || {
                libc::setsid();
                Ok(())
            });
        }
        let mark = mark_tree(&mut command);
        (command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap(), mark)
    }

    fn first_line(child: &mut Child) -> String {
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(child.stdout.take().unwrap()), &mut line).unwrap();
        line.trim().to_string()
    }

    fn alive(id: u32) -> bool {
        if cfg!(target_os = "linux") {
            return std::fs::read_to_string(format!("/proc/{id}/stat")).is_ok_and(|s| !s.contains(") Z"));
        }
        let (name, args) = if cfg!(windows) {
            ("tasklist", vec!["/NH".into(), "/FI".into(), format!("PID eq {id}")])
        } else {
            ("ps", vec!["-o".into(), "stat=".into(), "-p".into(), id.to_string()])
        };
        let out = Command::new(name).args(args).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if cfg!(windows) {
            text.contains(&id.to_string())
        } else {
            !text.is_empty() && !text.starts_with('Z')
        }
    }

    fn gone(id: u32) -> bool {
        let until = Instant::now() + Duration::from_secs(10);
        while alive(id) {
            if Instant::now() > until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    #[test]
    fn stopping_ends_what_a_program_started() {
        let programs = Programs::default();
        let (mut child, mark) = family();
        programs.add(&child, mark);
        let second = first_line(&mut child).parse().unwrap();
        assert!(alive(second) && alive(child.id()));
        programs.stop();
        assert!(gone(second) && gone(child.id()));
        assert!(programs.stopped());
    }

    #[test]
    fn many_programs_that_ended_are_forgotten() {
        let programs = Programs::default();
        for _ in 0..MANY + 20 {
            let mut child = Command::new(if cfg!(windows) { "whoami" } else { "true" }).stdout(Stdio::null()).spawn().unwrap();
            programs.add(&child, 1);
            while ended(&mut child).unwrap().is_none() {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        let left = programs.groups().len();
        assert!(cfg!(all(unix, not(target_os = "linux"))) || left <= 40, "{left}");
    }

    /// It is in a session of its own, and nobody of its family is left.
    #[cfg(target_os = "linux")]
    #[test]
    fn who_lost_its_family_is_found() {
        let programs = Programs::default();
        let mut command = Command::new("sh");
        command.args(["-c", "(setsid sleep 60 >/dev/null 2>&1 & echo $!)"]).stdout(Stdio::piped());
        let mark = mark_tree(&mut command);
        let mut child = command.spawn().unwrap();
        programs.add(&child, mark);
        let left = first_line(&mut child).parse().unwrap();
        while ended(&mut child).unwrap().is_none() {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(alive(left));
        forget_ended(&mut programs.groups());
        assert_eq!(programs.groups().len(), 1);
        programs.stop();
        assert!(gone(left));
    }
}
