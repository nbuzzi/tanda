//! Starts programs, without a shell in between.
use crate::programs::{self, mark_tree, Programs};
use std::ffi::OsStr;
use std::io::{self, ErrorKind, Read, Write};
#[cfg(unix)]
use std::os::fd::AsRawFd as Raw;
#[cfg(windows)]
use std::os::windows::io::AsRawHandle as Raw;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
#[cfg(unix)]
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tanda_core::Error;

/// Of each stream the first and the last bytes are kept, this many of each.
const KEPT: usize = 5 << 20;

/// How long a program may take when the run has no limit of time. One that hangs must not hold up a service for ever.
const LONGEST: Duration = Duration::from_secs(600);

pub struct Limits<'a> {
    /// What is left of the time of the run, or None when that has no limit
    pub time: Option<Duration>,
    /// The run was stopped, and the program goes with it.
    pub stopped: &'a dyn Fn() -> bool,
    /// With it, what a program leaves running stays in its group and ends when this does.
    pub hold: Option<&'a Programs>,
}

pub struct Out {
    pub code: i64,
    pub out: String,
    pub err: String,
}

/// Runs a program in `root` until it ends, or until the time is over or the run is stopped: then everything that it started is stopped. `began` is called
/// once it runs.
pub fn run(root: &Path, name: &str, args: &[&str], input: Option<&str>, limits: Limits, began: impl FnOnce()) -> Result<Out, Error> {
    let fail = |msg: String| Error::new("R012", msg);
    if let Some(arg) = args.iter().find(|a| a.contains('\0')) {
        return Err(fail(format!("an argument for {name} has a zero character: {arg:?}")));
    }
    let program = locate(root, name, std::env::var_os("PATH").as_deref())?;
    if is_script(&program) {
        script_args(name, args)?;
    }
    let mut command = Command::new(&program);
    command.args(args).current_dir(root).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(target_os = "linux")]
    crate::outside(&mut command);
    command.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() });
    prepare(&mut command);
    let mark = if limits.hold.is_some() { mark_tree(&mut command) } else { 0 };
    let mut child = command.spawn().map_err(|e| fail(format!("cannot start {name}: {}", crate::store::reason(&e))))?;
    began();
    let group = match limits.hold {
        Some(programs) => {
            programs.add(&child, mark);
            None
        }
        None => Some(Group::of(&child)),
    };
    if let (Some(mut pipe), Some(text)) = (child.stdin.take(), input) {
        let text = text.to_string();
        // A program does not have to read its input, so an error here means nothing.
        std::thread::spawn(move || drop(pipe.write_all(text.as_bytes())));
    }
    let mut output = Output::of(&mut child);
    let time = limits.time.unwrap_or(LONGEST);
    let status =
        output.start().and_then(|()| watch(group.as_ref(), limits.hold, &mut child, &mut output, Instant::now() + time, limits.stopped));
    // Once its end was seen its number may belong to another program, so then nothing is stopped.
    match (&status, &group, limits.hold) {
        (Ok(Some(_)), _, _) => {}
        (Ok(None), Some(group), _) => {
            group.kill(&mut child);
            let _ = child.wait();
        }
        (Ok(None), None, Some(programs)) => programs.end(&child),
        (Err(_), Some(group), _) => {
            if !matches!(group.look(&mut child), Ok(Some(_))) {
                group.kill(&mut child);
                let _ = child.wait();
            }
        }
        (Err(_), None, Some(programs)) => {
            if !matches!(programs::ended(&mut child), Ok(Some(_))) {
                programs.end(&child);
            }
        }
        (_, None, None) => {}
    }
    let status = status.map_err(|e| fail(format!("{name} cannot be followed: its output or its end cannot be read: {e}")))?;
    if status.is_none() {
        let _ = output.take(); // its last words, for the message
    }
    let [out, err] = output.leave();
    let Some(exit_code) = status else {
        if (limits.stopped)() || limits.hold.is_some_and(Programs::stopped) {
            return Err(crate::stopped());
        }
        let last = tail(if err.trim().is_empty() { &out } else { &err });
        // Only the limit of the run is one that the program cannot go on after.
        return Err(Error::new(
            if limits.time.is_some() { "R009" } else { "R012" },
            format!("{name} was stopped after {} s, with everything it started{last}", time.as_secs_f64().ceil()),
        ));
    };
    Ok(Out { code: exit_code, out, err })
}

/// `git exited with 128: fatal: not a git repository`
pub fn check(name: &str, out: &Out) -> Result<(), Error> {
    let said = tail(if out.err.trim().is_empty() { &out.out } else { &out.err });
    match out.code {
        0 => Ok(()),
        code => Err(Error::new("R012", format!("{name} exited with {code}{said}"))),
    }
}

/// The end of an output, for a message.
fn tail(text: &str) -> String {
    let text = text.trim();
    let start = text.char_indices().rev().take(1000).last().map_or(0, |(i, _)| i);
    let lines: Vec<&str> = text[start..].lines().collect();
    match lines.len() {
        0 => String::new(),
        n => format!(": {}", lines[n.saturating_sub(10)..].join("\n")),
    }
}

/// The file of a program. Only absolute folders of PATH count, so that a file of the project never runs in its place by accident.
pub fn locate(root: &Path, name: &str, path: Option<&OsStr>) -> Result<PathBuf, Error> {
    if name.is_empty() || name.contains('\0') {
        return Err(Error::new("R012", "the name of the program is empty or has a zero character"));
    }
    if is_path(name) {
        let full = root.join(name);
        return candidates(&full)
            .into_iter()
            .find(|p| runs(p))
            .ok_or_else(|| Error::new("R012", format!("{name} is not a program that can be started")));
    }
    let folders = path.map(std::env::split_paths).into_iter().flatten().filter(|p| p.is_absolute());
    folders.flat_map(|folder| candidates(&folder.join(name))).find(|p| runs(p)).ok_or_else(|| {
        let hint = if name.contains(' ') { ": its arguments are a list, as in exec(\"git\", [\"status\"])" } else { "" };
        Error::new("R012", format!("there is no program {name:?} in PATH{hint}"))
    })
}

pub fn is_path(name: &str) -> bool {
    name.contains('/') || (cfg!(windows) && name.contains(['\\', ':']))
}

#[cfg(not(windows))]
fn candidates(path: &Path) -> Vec<PathBuf> {
    vec![path.into()]
}
#[cfg(windows)]
fn candidates(path: &Path) -> Vec<PathBuf> {
    const KINDS: [&str; 4] = ["com", "exe", "bat", "cmd"];
    if path.extension().and_then(|e| e.to_str()).is_some_and(|e| KINDS.contains(&&*e.to_lowercase())) {
        return vec![path.into()];
    }
    let add = |kind: &&str| {
        let mut name = path.as_os_str().to_owned();
        name.push(".");
        name.push(kind);
        PathBuf::from(name)
    };
    KINDS.iter().map(add).collect()
}

#[cfg(unix)]
fn runs(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
#[cfg(not(unix))]
fn runs(path: &Path) -> bool {
    path.is_file()
}

/// On Windows npm and many others are scripts, which cmd.exe runs.
fn is_script(path: &Path) -> bool {
    cfg!(windows) && path.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(&*e.to_lowercase(), "bat" | "cmd"))
}

/// cmd.exe reads the arguments again, and the script passes them on. The standard library quotes them, which protects everything
/// except these characters, that can end the quotes or are replaced inside of them.
fn script_args(name: &str, args: &[&str]) -> Result<(), Error> {
    let risky = |c: char| c < ' ' || matches!(c, '"' | '%' | '!');
    match args.iter().find(|a| a.contains(risky)) {
        None => Ok(()),
        Some(arg) => Err(Error::new(
            "R012",
            format!("{name} is a script of cmd.exe on Windows, and the argument {arg:?} cannot be passed to it safely: it must not have \" % ! or line breaks"),
        )),
    }
}

#[cfg(unix)]
pub fn code(status: &ExitStatus) -> i64 {
    use std::os::unix::process::ExitStatusExt;
    status.code().map_or_else(|| 128 + i64::from(status.signal().unwrap_or(0)), i64::from)
}
#[cfg(not(unix))]
pub fn code(status: &ExitStatus) -> i64 {
    status.code().map_or(-1, i64::from)
}

/// Reads what a program writes until it ends, or gives nothing when the time is over or the run is stopped before that.
///
/// Whoever waits for the end also reads, one after the other, so nothing depends on how fast another thread is: when the end is seen,
/// all that the program wrote is stored here or waits in the pipes, and one more `take` has the whole of it.
fn watch(
    group: Option<&Group>,
    hold: Option<&Programs>,
    child: &mut Child,
    output: &mut Output,
    end: Instant,
    stopped: &dyn Fn() -> bool,
) -> io::Result<Option<i64>> {
    #[cfg(test)]
    std::thread::sleep(LATE.get());
    let mut ended = None;
    let mut last = Instant::now();
    loop {
        if ended.is_none() {
            // A program may leave another one running that keeps the pipes open. It gets a second to say something, and no more.
            let done = match group {
                Some(group) => group.look(child)?.map(|status| code(&status)),
                None => programs::ended(child)?,
            };
            ended = done.map(|status| (status, end.min(Instant::now() + Duration::from_secs(1))));
        }
        let now = Instant::now();
        let news = output.take()?; // always after `look`, and before every way out
        let until = match ended {
            Some((status, until)) if now >= until || output.is_closed() => return Ok(Some(status)),
            Some((_, until)) => until,
            None if now >= end || stopped() || hold.is_some_and(Programs::stopped) => return Ok(None),
            None => end,
        };
        if news {
            last = now;
        } else {
            // Short programs are noticed at once, and long ones cost nothing.
            let pause = ((now - last) / 20).clamp(Duration::from_micros(200), Duration::from_millis(20));
            output.pause(pause.min(until - now));
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Tests only: the output of a program that this thread starts is read this much later, as on a computer that is busy.
    pub static LATE: std::cell::Cell<Duration> = const { std::cell::Cell::new(Duration::ZERO) };
}

#[derive(Default)]
struct Kept {
    head: Vec<u8>,
    tail: Vec<u8>,
    cut: usize,
}

impl Kept {
    fn add(&mut self, bytes: &[u8]) {
        let (first, rest) = bytes.split_at(bytes.len().min(KEPT - self.head.len()));
        self.head.extend_from_slice(first);
        self.tail.extend_from_slice(rest);
        if self.tail.len() > 2 * KEPT {
            let cut = self.tail.len() - KEPT;
            self.tail.drain(..cut);
            self.cut += cut;
        }
    }
    fn text(&self) -> String {
        let extra = self.tail.len().saturating_sub(KEPT);
        let (head, tail) = (&self.head, &self.tail[extra..]);
        match self.cut + extra {
            0 => String::from_utf8_lossy(&[head, tail].concat()).into_owned(),
            cut => format!("{}\n... {cut} bytes left out ...\n{}", String::from_utf8_lossy(head), String::from_utf8_lossy(tail)),
        }
    }
}

trait Pipe: Read + Raw + Send {}
impl<T: Read + Raw + Send> Pipe for T {}

/// What a program writes, as output and as errors. A pipe is there until nobody can write to it any more.
struct Output {
    streams: [(Option<Box<dyn Pipe>>, Kept); 2],
    buf: Vec<u8>,
}

impl Output {
    fn of(child: &mut Child) -> Output {
        let out = child.stdout.take().map(|p| Box::new(p) as Box<dyn Pipe>);
        let err = child.stderr.take().map(|p| Box::new(p) as Box<dyn Pipe>);
        Output { streams: [(out, Kept::default()), (err, Kept::default())], buf: vec![0; 1 << 16] }
    }

    fn start(&self) -> io::Result<()> {
        self.pipes().try_for_each(|p| blocking(p, false))
    }

    fn pipes(&self) -> impl Iterator<Item = &dyn Pipe> {
        self.streams.iter().filter_map(|(pipe, _)| pipe.as_deref())
    }

    fn is_closed(&self) -> bool {
        self.pipes().next().is_none()
    }

    /// Stores all that is waiting now, and says if there was something new. It never waits, and it ends also when somebody writes
    /// without end: more than what a pipe holds is never waiting.
    fn take(&mut self) -> io::Result<bool> {
        let mut news = false;
        for (slot, kept) in &mut self.streams {
            let Some(pipe) = slot else { continue };
            let Some(mut left) = waiting(&**pipe)? else {
                (*slot, news) = (None, true);
                continue;
            };
            while left > 0 {
                let most = left.min(self.buf.len());
                match pipe.read(&mut self.buf[..most]) {
                    Ok(0) => break,
                    Ok(n) => {
                        kept.add(&self.buf[..n]);
                        (left, news) = (left - n, true);
                    }
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break, // the program took it back: it can open its own output
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(news)
    }

    /// The texts. What still runs and writes would be stopped by a closed pipe, so somebody goes on reading.
    fn leave(self) -> [String; 2] {
        self.streams.map(|(pipe, kept)| {
            if let Some(mut pipe) = pipe {
                std::thread::spawn(move || blocking(&*pipe, true).and_then(|()| io::copy(&mut pipe, &mut io::sink())));
            }
            kept.text()
        })
    }

    /// Waits this long, or on Unix only until there is something to read.
    #[cfg(unix)]
    fn pause(&self, time: Duration) {
        let mut look: Vec<_> = self.pipes().map(|p| libc::pollfd { fd: p.as_raw_fd(), events: libc::POLLIN, revents: 0 }).collect();
        if look.is_empty() {
            return std::thread::sleep(time);
        }
        let millis = time.as_micros().div_ceil(1000) as libc::c_int; // at most 20
                                                                     // SAFETY: the list has this length and its pipes are open. An error only makes the pause shorter.
        unsafe { libc::poll(look.as_mut_ptr(), look.len() as _, millis) };
    }
    #[cfg(windows)]
    fn pause(&self, time: Duration) {
        std::thread::sleep(time);
    }
}

/// How many bytes can be read now, or nothing when there are none and nobody can write any more.
#[cfg(unix)]
fn waiting(pipe: &dyn Pipe) -> io::Result<Option<usize>> {
    let mut look = libc::pollfd { fd: pipe.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    let mut bytes: libc::c_int = 0;
    // SAFETY: the pipe is open, and both calls write only into these two. First comes the end: nothing can be added after it. Without
    // an answer about it the pipe counts as open.
    let result = unsafe {
        libc::poll(&mut look, 1, 0);
        libc::ioctl(look.fd, libc::FIONREAD as _, &mut bytes)
    };
    match bytes {
        _ if result < 0 => Err(io::Error::last_os_error()),
        0 if look.revents & libc::POLLHUP != 0 => Ok(None),
        n => Ok(Some(n as usize)),
    }
}
#[cfg(windows)]
fn waiting(pipe: &dyn Pipe) -> io::Result<Option<usize>> {
    use std::ptr::null_mut;
    use windows_sys::Win32::{Foundation::ERROR_BROKEN_PIPE, System::Pipes::PeekNamedPipe};
    let mut bytes = 0;
    // SAFETY: the pipe is open, and only the number is written. It breaks when nobody can write any more and all was read.
    if unsafe { PeekNamedPipe(pipe.as_raw_handle() as _, null_mut(), 0, null_mut(), &mut bytes, null_mut()) } != 0 {
        return Ok(Some(bytes as usize));
    }
    match io::Error::last_os_error() {
        e if e.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) => Ok(None),
        e => Err(e),
    }
}

/// If reading waits until there is something. On Windows it always does, but there only we can read from the pipe, so what is waiting
/// stays there.
#[cfg(unix)]
fn blocking(pipe: &dyn Pipe, yes: bool) -> io::Result<()> {
    let mut never = libc::c_int::from(!yes);
    // SAFETY: the pipe is open, and the number is only read.
    match unsafe { libc::ioctl(pipe.as_raw_fd(), libc::FIONBIO as _, &mut never) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}
#[cfg(windows)]
fn blocking(_: &dyn Pipe, _: bool) -> io::Result<()> {
    Ok(())
}

/// A session of its own: it can be stopped as a whole, and a program that wants to ask for a password on the terminal finds none and
/// fails, instead of waiting for an answer that never comes.
#[cfg(unix)]
fn prepare(command: &mut Command) {
    #[cfg(target_os = "linux")]
    let parent = std::process::id() as i32;
    let session = move || {
        // SAFETY: setsid takes nothing and changes only this process.
        if unsafe { libc::setsid() } < 0 {
            return Err(io::Error::last_os_error());
        }
        // The program ends when the thread that started it does, which waits for it: so also when `tanda` is killed.
        // SAFETY: both calls take only numbers and touch no memory.
        #[cfg(target_os = "linux")]
        if unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong) < 0 || libc::getppid() != parent } {
            return Err(ErrorKind::Interrupted.into()); // it was killed already
        }
        Ok(())
    };
    // SAFETY: between fork and exec only setsid, prctl and getppid are called, which is allowed there, and no memory is asked for.
    unsafe { std::os::unix::process::CommandExt::pre_exec(command, session) };
}
#[cfg(windows)]
fn prepare(command: &mut Command) {
    std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0000);
    // CREATE_NO_WINDOW
}

/// The groups of the programs that run now. A number is here only as long as nobody waited for its program, so it belongs to no other.
#[cfg(unix)]
static RUNNING: Mutex<Vec<i32>> = Mutex::new(vec![]);

/// Ends all programs that run now, with everything that they started, right before the process ends without waiting for anything.
/// On Windows the system does that by itself: see `Group`.
pub fn end_all() {
    #[cfg(unix)]
    for group in crate::lock(&RUNNING).iter() {
        // SAFETY: only sends a signal, and the number belongs to a program of ours.
        unsafe { libc::kill(-group, libc::SIGKILL) };
    }
}

/// A program and everything that it started.
#[cfg(unix)]
struct Group(i32);
#[cfg(unix)]
impl Group {
    fn of(child: &Child) -> Group {
        let group = child.id() as i32;
        crate::lock(&RUNNING).push(group);
        Group(group)
    }
    /// Has the program ended? What it leaves running goes on then.
    fn look(&self, child: &mut Child) -> io::Result<Option<ExitStatus>> {
        let mut all = crate::lock(&RUNNING);
        let status = child.try_wait()?;
        if status.is_some() {
            all.retain(|group| *group != self.0);
        }
        Ok(status)
    }
    fn kill(&self, child: &mut Child) {
        // SAFETY: only sends a signal. The child was not waited for, so its number cannot belong to another program.
        unsafe { libc::kill(-self.0, libc::SIGKILL) };
        let _ = child.kill(); // in case that it left the group
        crate::lock(&RUNNING).retain(|group| *group != self.0);
    }
}

/// A job holds a program and everything that it starts from then on. While the program runs, all of them end when the job is closed,
/// and the system closes it when this process ends, however that happens.
#[cfg(windows)]
struct Group(windows_sys::Win32::Foundation::HANDLE);
#[cfg(windows)]
impl Group {
    fn of(child: &Child) -> Group {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW};
        // SAFETY: both handles are open. When it fails, because the program has ended already, `kill` only reaches the program.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            let group = Group(job);
            if !job.is_null() {
                group.end_with_us(true);
                AssignProcessToJobObject(job, child.as_raw_handle() as _);
            }
            group
        }
    }
    fn end_with_us(&self, yes: bool) {
        use windows_sys::Win32::System::JobObjects::*;
        // SAFETY: the structure is only numbers, where zero is no limit. The call reads it, with its size, and the handle is open.
        unsafe {
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            if yes {
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            }
            let size = std::mem::size_of_val(&limits) as u32;
            SetInformationJobObject(self.0, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size);
        }
    }
    /// Has the program ended? What it leaves running goes on then.
    fn look(&self, child: &mut Child) -> io::Result<Option<ExitStatus>> {
        let status = child.try_wait()?;
        if status.is_some() && !self.0.is_null() {
            self.end_with_us(false);
        }
        Ok(status)
    }
    fn kill(&self, child: &mut Child) {
        if !self.0.is_null() {
            // SAFETY: the handle stays open until this value is dropped.
            unsafe { windows_sys::Win32::System::JobObjects::TerminateJobObject(self.0, 1) };
        }
        let _ = child.kill(); // in case that it was not in the job
    }
}
#[cfg(windows)]
impl Drop for Group {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: nobody uses the handle after this. The programs in the job go on when the first one ended by itself.
            unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    fn within(seconds: u64) -> Limits<'static> {
        Limits { time: Some(Duration::from_secs(seconds)), stopped: &|| false, hold: None }
    }

    #[test]
    fn scripts_get_no_risky_arguments() {
        for bad in ["a\"b", "%PATH%", "a\nb", "!x!"] {
            assert_eq!(script_args("npm", &["run", bad]).unwrap_err().code, "R012");
        }
        script_args("npm", &["run", "a & b | c > d", "^1.0", ""]).unwrap();
    }

    #[test]
    fn long_output_keeps_both_ends() {
        let mut kept = Kept::default();
        for i in 0..3_000_000u32 {
            kept.add(format!("{i:08}\n").as_bytes());
        }
        let text = kept.text();
        assert!(text.starts_with("00000000\n00000001") && text.ends_with("02999999\n"));
        assert!(text.contains(&format!("... {} bytes left out ...", 27_000_000 - 2 * KEPT)), "{}", kept.cut);
        assert!(text.len() < 2 * KEPT + 100);
    }

    /// The tests of programs are for Unix. These are the same promises on Windows.
    #[test]
    #[cfg(windows)]
    fn output_is_whole_on_windows() {
        // What is promised is that nothing is lost. A busy computer takes more than a minute for the 20,000 lines of `cmd`.
        let cmd = |script: &str| run(&std::env::temp_dir(), "cmd", &["/d", "/c", script], None, within(300), || {}).unwrap();
        LATE.set(Duration::from_secs(2));
        let done = cmd("echo a& echo b>&2& exit 3");
        assert_eq!((done.code, done.out.trim(), done.err.trim()), (3, "a", "b"));
        LATE.set(Duration::ZERO);
        let lines = cmd("for /l %i in (1,1,20000) do @echo line %i").out;
        assert!(lines.lines().count() == 20_000 && lines.ends_with("line 20000\r\n"));
        let start = Instant::now();
        assert!(cmd("echo mine& start /b ping -n 30 127.0.0.1").out.starts_with("mine"));
        assert!(start.elapsed() < Duration::from_secs(15), "{:?}", start.elapsed());
    }

    #[test]
    #[cfg(windows)]
    fn time_is_over_for_the_whole_family_on_windows() {
        let dir = tempfile::tempdir().unwrap();
        // With `.\` it is found also where the current folder is not looked at.
        std::fs::write(dir.path().join("later.bat"), "@ping -n 6 127.0.0.1 >nul\r\n@echo x> lives\r\n").unwrap();
        std::fs::write(dir.path().join("main.bat"), "@start /b cmd /c .\\later.bat\r\n@echo last words\r\n@ping -n 60 127.0.0.1 >nul\r\n")
            .unwrap();
        let start = Instant::now();
        let e = run(dir.path(), "cmd", &["/d", "/c", ".\\main.bat"], None, within(3), || {}).err().unwrap();
        assert!(e.code == "R009" && e.msg.ends_with(": last words"), "{e}");
        assert!(start.elapsed() < Duration::from_secs(30), "{:?}", start.elapsed());
        // What it started would write this file after 5 seconds.
        std::thread::sleep(Duration::from_secs(8));
        assert!(!dir.path().join("lives").exists());
    }

    #[test]
    #[cfg(windows)]
    fn several_at_once_on_windows() {
        std::thread::scope(|s| {
            for name in ["one", "two", "three", "four", "five", "six"] {
                s.spawn(move || {
                    let script = format!("for /l %i in (1,1,3000) do @echo {name} %i");
                    let done = run(&std::env::temp_dir(), "cmd", &["/d", "/c", &script], None, within(100), || {}).unwrap();
                    let right: String = (1..=3000).map(|i| format!("{name} {i}\r\n")).collect();
                    assert!(done.out == right && done.err.is_empty() && done.code == 0, "{name}: {}", done.out.len());
                });
            }
        });
    }

    #[test]
    fn ends_of_output() {
        assert_eq!(tail(" \n"), "");
        assert_eq!(tail("a\nb\n"), ": a\nb");
        assert!(tail(&"ñ".repeat(5000)).chars().count() == 1002);
    }
}
