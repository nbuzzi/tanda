//! A terminal of Windows: a pseudo console between two pipes and the shell. The shell is in a job from its first moment, so that everything
//! it starts ends with the terminal, and with this process.
use super::Shell;
use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Console::{ClosePseudoConsole, CreatePseudoConsole, ResizePseudoConsole, COORD, HPCON};
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::*;

pub struct Pty {
    /// None: closed. Closing it ends the output.
    console: Mutex<Option<HPCON>>,
    job: OwnedHandle,
    shell: OwnedHandle,
}
// SAFETY: handles belong to the process and not to a thread.
unsafe impl Send for Pty {}
// SAFETY: the same, and the console is behind a lock.
unsafe impl Sync for Pty {}

fn check(result: i32) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write): (HANDLE, HANDLE) = (null_mut(), null_mut());
    // SAFETY: the system writes two open handles, which belong to nobody else. They are not inherited.
    unsafe {
        check(CreatePipe(&mut read, &mut write, null(), 0))?;
        Ok((OwnedHandle::from_raw_handle(read as _), OwnedHandle::from_raw_handle(write as _)))
    }
}

fn corner(columns: u16, rows: u16) -> COORD {
    COORD { X: columns as i16, Y: rows as i16 }
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// Most shells do not understand the form with `\\?\`.
fn plain(path: &Path) -> std::path::PathBuf {
    crate::needs::plain(path).into()
}

/// All variables of this process and some more, as the system wants them: sorted, each with a zero at its end.
fn variables(more: &[(&str, &str)]) -> Vec<u16> {
    let mut all: Vec<(String, Vec<u16>)> = vec![];
    for (name, value) in std::env::vars_os() {
        let key = name.to_string_lossy().to_uppercase();
        if more.iter().any(|(n, _)| *n == key) {
            continue;
        }
        let mut text: Vec<u16> = name.encode_wide().collect();
        text.push(u16::from(b'='));
        text.extend(value.encode_wide());
        all.push((key, text));
    }
    all.extend(more.iter().map(|(n, v)| (n.to_string(), format!("{n}={v}").encode_utf16().collect())));
    all.sort();
    let mut out = vec![];
    for (_, text) in all {
        out.extend(text);
        out.push(0);
    }
    out.push(0);
    out
}

pub fn start(shell: &Shell, place: &Path, columns: u16, rows: u16) -> io::Result<(Pty, File, File)> {
    let ((their_input, input), (output, their_output)) = (pipe()?, pipe()?);
    let mut console: HPCON = 0;
    // SAFETY: both handles are open. The console makes its own copies of them.
    let made = unsafe {
        CreatePseudoConsole(corner(columns, rows), their_input.as_raw_handle() as _, their_output.as_raw_handle() as _, 0, &mut console)
    };
    if made < 0 {
        return Err(io::Error::from_raw_os_error(made));
    }
    // Without our copies the output ends when the console is closed.
    drop((their_input, their_output));
    let started = in_console(shell, place, console);
    match started {
        Ok((job, shell)) => Ok((Pty { console: Mutex::new(Some(console)), job, shell }, File::from(output), File::from(input))),
        Err(e) => {
            // SAFETY: it is open and nobody else has it.
            unsafe { ClosePseudoConsole(console) };
            Err(e)
        }
    }
}

fn in_console(shell: &Shell, place: &Path, console: HPCON) -> io::Result<(OwnedHandle, OwnedHandle)> {
    // SAFETY: all pointers are to values that live until the call that uses them is over, with the sizes that are said. Each handle that the
    // system gives has one owner.
    unsafe {
        let job = CreateJobObjectW(null(), null());
        check((!job.is_null()) as i32)?;
        let job = OwnedHandle::from_raw_handle(job as _);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let kind = JobObjectExtendedLimitInformation;
        check(SetInformationJobObject(
            job.as_raw_handle() as _,
            kind,
            std::ptr::from_ref(&limits).cast(),
            std::mem::size_of_val(&limits) as u32,
        ))?;

        let mut size = 0;
        InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut size);
        let mut room = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
        let list: LPPROC_THREAD_ATTRIBUTE_LIST = room.as_mut_ptr().cast();
        check(InitializeProcThreadAttributeList(list, 2, 0, &mut size))?;
        struct List(LPPROC_THREAD_ATTRIBUTE_LIST);
        impl Drop for List {
            fn drop(&mut self) {
                // SAFETY: it was made above, and this is the end of it.
                unsafe { DeleteProcThreadAttributeList(self.0) };
            }
        }
        let list = List(list);
        // The console itself is the value, not a pointer to it.
        let word = std::mem::size_of::<HANDLE>();
        check(UpdateProcThreadAttribute(
            list.0,
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
            console as *const _,
            word,
            null_mut(),
            null(),
        ))?;
        let jobs = [job.as_raw_handle() as HANDLE];
        check(UpdateProcThreadAttribute(
            list.0,
            0,
            PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
            jobs.as_ptr().cast(),
            word,
            null_mut(),
            null(),
        ))?;

        let mut start: STARTUPINFOEXW = std::mem::zeroed();
        start.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        // Empty ones, or the shell would write into the pipes of this process.
        start.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        start.lpAttributeList = list.0;
        let program = wide(shell.program.as_os_str());
        // The program comes from our list, and has no quotes in its name.
        let mut line = wide(OsStr::new(&format!("\"{}\" {}", shell.program.display(), shell.args.join(" ")).trim_end().to_string()));
        let variables = variables(&[("TERM_PROGRAM", "tanda-ide"), ("COLORTERM", "truecolor")]);
        let place = wide(plain(place).as_os_str());
        let mut made: PROCESS_INFORMATION = std::mem::zeroed();
        check(CreateProcessW(
            program.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            variables.as_ptr().cast(),
            place.as_ptr(),
            &start.StartupInfo,
            &mut made,
        ))?;
        drop(OwnedHandle::from_raw_handle(made.hThread as _));
        Ok((job, OwnedHandle::from_raw_handle(made.hProcess as _)))
    }
}

impl Pty {
    /// Waits for the end of the shell, and ends what it left behind.
    pub fn wait(&self) -> Option<i64> {
        let mut code = 0;
        // SAFETY: the handles are open as long as this value lives.
        unsafe {
            WaitForSingleObject(self.shell.as_raw_handle() as _, INFINITE);
            GetExitCodeProcess(self.shell.as_raw_handle() as _, &mut code);
        }
        self.stop();
        self.close();
        Some(i64::from(code as i32))
    }

    pub fn stop(&self) {
        // SAFETY: as above.
        unsafe { TerminateJobObject(self.job.as_raw_handle() as _, 1) };
    }

    /// The console writes what it still has, and then the output ends. Somebody has to read meanwhile.
    fn close(&self) {
        if let Some(console) = super::lock(&self.console).take() {
            // SAFETY: it was open, and nobody can take it from here again.
            unsafe { ClosePseudoConsole(console) };
        }
    }

    pub fn resize(&self, columns: u16, rows: u16) -> io::Result<()> {
        match &*super::lock(&self.console) {
            None => Ok(()),
            // SAFETY: it is open as long as the lock is held.
            Some(console) => match unsafe { ResizePseudoConsole(*console, corner(columns, rows)) } {
                n if n < 0 => Err(io::Error::from_raw_os_error(n)),
                _ => Ok(()),
            },
        }
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        self.stop();
        self.close();
    }
}
