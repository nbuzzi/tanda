//! A terminal of Unix: two ends of a line, and a shell that has one of them as its own terminal.
use super::Shell;
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;

pub struct Pty {
    ours: OwnedFd,
    shell: u32,
    /// What the system knows all of its programs by
    mark: u64,
    /// Still not waited for, so its number is its own.
    alive: Mutex<bool>,
}

fn check(result: libc::c_int) -> io::Result<libc::c_int> {
    if result == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}

fn window(columns: u16, rows: u16) -> libc::winsize {
    libc::winsize { ws_row: rows, ws_col: columns, ws_xpixel: 0, ws_ypixel: 0 }
}

pub fn start(shell: &Shell, place: &Path, columns: u16, rows: u16) -> io::Result<(Pty, File, File)> {
    let (mut ours, mut theirs, mut size) = (-1, -1, window(columns, rows));
    // SAFETY: the system writes two numbers of open files, which belong to nobody else.
    let (ours, theirs) = unsafe {
        check(libc::openpty(&mut ours, &mut theirs, std::ptr::null_mut(), std::ptr::null_mut(), &raw mut size))?;
        (OwnedFd::from_raw_fd(ours), OwnedFd::from_raw_fd(theirs))
    };
    for end in [&ours, &theirs] {
        // SAFETY: the file is open. Programs that are started meanwhile must not get it.
        check(unsafe { libc::fcntl(end.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) })?;
    }
    let mut command = Command::new(&shell.program);
    command.args(&shell.args).current_dir(place);
    #[cfg(target_os = "linux")]
    tanda_host::outside(&mut command);
    command.env("TERM", "xterm-256color").env("COLORTERM", "truecolor").env("TERM_PROGRAM", "tanda-ide");
    command.stdin(Stdio::from(theirs.try_clone()?)).stdout(Stdio::from(theirs.try_clone()?)).stderr(Stdio::from(theirs));
    // SAFETY: only system calls, between `fork` and the start of the shell.
    unsafe {
        command.pre_exec(|| {
            check(libc::setsid())?;
            check(libc::ioctl(0, libc::TIOCSCTTY as _, 0))?;
            // Rust ignores this one, and the programs in the terminal expect the usual.
            libc::signal(libc::SIGPIPE, libc::SIG_DFL);
            Ok(())
        });
    }
    let mark = tanda_host::mark_tree(&mut command);
    let shell = command.spawn()?.id();
    tanda_host::watch_tree(shell, mark, true);
    let (output, input) = (File::from(ours.try_clone()?), File::from(ours.try_clone()?));
    Ok((Pty { ours, shell, mark, alive: Mutex::new(true) }, output, input))
}

impl Pty {
    /// Waits for the end of the shell, and ends what it left behind.
    pub fn wait(&self) -> Option<i64> {
        // SAFETY: `info` is only written by the call, and zero is a value of it. WNOWAIT: the number of the shell stays its own.
        let info = unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            while libc::waitid(libc::P_PID, self.shell as libc::id_t, &mut info, libc::WEXITED | libc::WNOWAIT) == -1 {
                if io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                    break;
                }
            }
            info
        };
        // SAFETY: the call above has filled it.
        let status = i64::from(unsafe { info.si_status() });
        let code = if info.si_code == libc::CLD_EXITED { status } else { 128 + status };
        let mut alive = super::lock(&self.alive);
        tanda_host::end_tree(self.shell, self.mark);
        // SAFETY: waits for our own child, which has ended.
        unsafe { libc::waitpid(self.shell as i32, std::ptr::null_mut(), 0) };
        *alive = false;
        tanda_host::watch_tree(self.shell, self.mark, false);
        Some(code)
    }

    pub fn stop(&self) {
        if *super::lock(&self.alive) {
            tanda_host::end_tree(self.shell, self.mark);
        }
    }

    pub fn resize(&self, columns: u16, rows: u16) -> io::Result<()> {
        // SAFETY: the file is open, and this is what the call takes.
        check(unsafe { libc::ioctl(self.ours.as_raw_fd(), libc::TIOCSWINSZ as _, &window(columns, rows)) }).map(drop)
    }
}
