//! The command `tanda`.
mod args;
mod build;
mod built;
#[cfg(windows)]
mod closing;
mod dap;
mod db;
mod fix;
mod mcp;
mod memory;
mod output;
mod pack;
mod report;
mod run;
mod tools;
mod wasm;
mod watch;

use args::{Command, Settings, Source};
use output::Cut;
use run::{Failure, Job, Jobs, Problem, Script};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tanda_core::{Error, Sources, Span};
use tanda_host::outlet::{self, Stream};

const GUIDE: &str = include_str!("../../../GUIDE.md");

/// Something that kept `tanda` from doing what was asked: one line on stderr, and this exit code.
struct Stop(i32, String);

fn main() {
    // A panic inside of a run is shown as an error of that run.
    std::panic::set_hook(Box::new(|info| {
        if std::env::var_os("RUST_BACKTRACE").is_some() {
            outlet::say(Stream::Err, format!("{info}\n{}\n", std::backtrace::Backtrace::force_capture()).into_bytes());
        }
    }));
    if let Some(code) = built::main() {
        end(code);
    }
    // One run of native code for the engine of the IDE, which starts this and nobody else.
    if std::env::args_os().nth(1).is_some_and(|word| word == tanda_ide::RUN_WORD) {
        tanda_ide::keep_pipes();
        tanda_ide::run_apart();
        return;
    }
    let words = std::env::args_os().skip(1).map(|arg| arg.into_string());
    let code = words
        .collect::<Result<Vec<_>, _>>()
        .map_err(|arg| format!("the argument {arg:?} is not valid text"))
        .and_then(args::parse)
        .map_err(|msg| Stop(2, msg))
        .and_then(|(command, settings)| start(command, settings))
        .unwrap_or_else(|Stop(code, msg)| {
            write(Stream::Err, &format!("tanda: {msg}"));
            code
        });
    end(code)
}

/// Writes and ends the line. Nobody reading any more is not an error, and gives false.
fn write(to: Stream, text: &str) -> bool {
    let end = if text.is_empty() || text.ends_with('\n') { "" } else { "\n" };
    outlet::say(to, [text, end].concat().into_bytes())
}

/// Ends the process. What a server still had to write gets a moment.
fn end(code: i32) -> ! {
    outlet::drain();
    std::process::exit(code)
}

fn show(text: &str) -> bool {
    write(Stream::Out, text)
}

/// Gives the exit code: 0 well, 1 error while running, 2 refused by the parser or the checker.
fn start(command: Command, mut set: Settings) -> Result<i32, Stop> {
    // The folders of a program that is built begin at its own project folder, where and when it runs.
    let named = !matches!(command, Command::Build(_));
    let folders = std::iter::once(&mut set.root).chain(set.read.iter_mut().chain(&mut set.write).filter(|_| named));
    for folder in folders {
        // Not `canonicalize`: its form of a path on Windows is one that many programs do not take as their folder.
        let full = std::path::absolute(&*folder).map_err(|e| Stop(2, format!("{}: {e}", folder.display())))?;
        if !full.is_dir() {
            return Err(Stop(2, format!("{} is not a folder", folder.display())));
        }
        *folder = full;
    }
    match command {
        Command::Help => drop(show(args::USAGE)),
        Command::Version => drop(show(concat!("tanda ", env!("CARGO_PKG_VERSION")))),
        Command::Guide => drop(show(GUIDE)),
        Command::Builtins(word) => drop(show(&tools::builtins(word.as_deref()).map_err(|msg| Stop(1, msg))?)),
        Command::Run(Source::File(path)) if set.watch => return watch::watch(&path, &set),
        Command::Run(Source::File(path)) if is_view(&path) => {
            return Err(Stop(2, format!("{0} is a view, and a program uses it. `tanda check {0}` checks it", path.display())));
        }
        Command::Run(from) => return run(&source(&from)?, &set, from != Source::Stdin),
        Command::Check(Source::File(path)) if is_view(&path) && !set.fix => return check(&Source::Text(only(&path, &set)?), &set),
        Command::Check(from) => return check(&from, &set),
        Command::Test(from) => return test(&from, &set),
        Command::Build(from) => return build(&source(&from)?, &set),
        Command::Undo => return undo(&set),
        Command::Db(ask) => return db::main(&ask, &set),
        Command::Lsp => return tanda_lsp::serve(std::io::stdin(), std::io::stdout()).map_err(|e| Stop(1, e.to_string())),
        Command::Dap(file) => return dap::serve(std::io::stdin(), std::io::stdout(), file, &set).map(|()| 0).map_err(|e| Stop(1, e)),
        Command::Wasm { file, out, runtime } => {
            let (code, err) = wasm::bundle(&file, &out, runtime.as_deref(), &set).map_err(|(c, m)| Stop(c, m))?;
            if let Some(msg) = err {
                write(Stream::Err, &msg);
                return Ok(code);
            }
            if set.json {
                show(&serde_json::json!({"ok": true, "out": out.display().to_string()}).to_string());
            } else {
                show(&format!("wrote wasm bundle to {}", out.display()));
            }
            return Ok(code);
        }
        Command::IdeServer => {
            tanda_ide::keep_pipes();
            let engine = Arc::new(std::sync::OnceLock::<tanda_ide::Local>::new());
            let ours = engine.clone();
            on_stop(move || {
                if let Some(engine) = ours.get() {
                    tanda_ide::Engine::end(engine);
                }
                std::process::exit(130)
            });
            let options = tanda_ide::Options { tanda: std::env::current_exe().ok(), ..Default::default() };
            let make = move |events| engine.get_or_init(|| tanda_ide::Local::new(events, options)).clone();
            tanda_ide::serve(std::io::stdin(), std::io::stdout(), make, || std::process::exit(1))
        }
        Command::Mcp => {
            let jobs = Arc::new(Jobs::default());
            let ours = jobs.clone();
            on_stop(move || ours.exit());
            let tools = tools::Tanda { settings: set };
            mcp::serve(std::io::stdin().lock(), std::io::stdout(), &tools, &jobs).map_err(|e| Stop(1, e.to_string()))?;
        }
    }
    Ok(0)
}

/// What Ctrl+C and the end of the terminal or the session do, instead of ending the process at once. The second time it does end at once,
/// except when that comes together with the first: `timeout` and a terminal that closes send the same stop twice.
fn on_stop(f: impl Fn() + Send + Sync + 'static) {
    const TOGETHER: Duration = Duration::from_secs(1);
    let f = Arc::new(f);
    let first = Arc::new(Mutex::new(None::<Instant>));
    let again = move || {
        let mut first = first.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(first) = *first {
            return first.elapsed() >= TOGETHER;
        }
        *first = Some(Instant::now());
        let f = f.clone();
        // Not on the thread of the handler, which has to notice the second time.
        std::thread::spawn(move || f());
        false
    };
    #[cfg(windows)]
    let (closed, ended) = (again.clone(), again.clone());
    #[cfg(unix)]
    let quiet: Vec<_> = [libc::SIGHUP, libc::SIGINT, libc::SIGTERM].into_iter().filter(|signal| ignores(*signal)).collect();
    // Without it the process ends at once, which is the usual behavior.
    let _ = ctrlc::set_handler(move || {
        if again() {
            tanda_host::end_programs();
            std::process::exit(130);
        }
    });
    #[cfg(unix)]
    for signal in quiet {
        // SAFETY: no pointer is given, and no code of this program runs for the signal.
        unsafe { libc::signal(signal, libc::SIG_IGN) };
    }
    // The system asks the last one first.
    #[cfg(windows)]
    closing::on_close(closed);
    // With a window the console is told nothing about the end of the session, and the window is.
    #[cfg(windows)]
    tanda_host::on_session_end(move || {
        ended();
    });
}

/// Was this process started so that a signal does not end it, as with `nohup` and with `&` in a script? `ctrlc` would undo that.
#[cfg(unix)]
fn ignores(signal: libc::c_int) -> bool {
    // SAFETY: a `sigaction` may be all zeros. The call changes nothing and only writes into this one.
    unsafe {
        let mut now: libc::sigaction = std::mem::zeroed();
        libc::sigaction(signal, std::ptr::null(), &mut now) == 0 && now.sa_sigaction == libc::SIG_IGN
    }
}

/// After a stop, the thread that waits for the run may be faster than the one that stopped it. That one has the last word.
fn unless_stopped(job: &Job) {
    while job.stopped() && !job.finished() {
        std::thread::park();
    }
}

/// `name` is what the user knows as the program that was stopped, and `how` cuts the list of what it saved.
fn job(name: &str, how: Cut) -> Arc<Job> {
    let name = name.to_string();
    let job = Arc::new(Job::default());
    let ours = job.clone();
    on_stop(move || stop(&ours, &name, how, "stopped", 130));
    job
}

/// Ends the run and the process, and says what it leaves behind. Nothing when the run is over already.
fn stop(ours: &Job, name: &str, how: Cut, why: &str, code: i32) {
    ours.finish();
    let back = ours.stop();
    // After the last step only the output is missing.
    if !ours.finished() {
        let stays = ours.stays();
        let mut text = match back {
            Err(error) => format!("{name}: {why}; {error}"),
            Ok(()) if stays.saved.is_empty() => format!("{name}: {why}, no file was changed"),
            Ok(()) => format!("{name}: {why}"),
        };
        let more = output::stays(&stays, how);
        if !more.is_empty() {
            text.push('\n');
            text.push_str(&more);
        }
        // Also a program that is no server must end here, when nobody reads this.
        outlet::begin();
        write(Stream::Err, &text);
        end(code);
    }
}

/// Code of `--release` does not count steps, and it is while counting them that the clock is looked at. So a thread looks at it here,
/// and ends the run as a stop does.
fn time_limit(job: &Arc<Job>, name: &str, set: &Settings) {
    let Some(seconds) = set.seconds.filter(|_| set.release) else { return };
    let (ours, name) = (job.clone(), name.to_string());
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(seconds));
        stop(&ours, &name, Cut::Command, &format!("R009 it took more than {seconds} s"), 1);
    });
}

fn source(from: &Source) -> Result<Script, Stop> {
    let bytes = match from {
        Source::Text(text) => return Ok(Script { text: text.clone(), file: None, pack: None }),
        Source::File(path) => std::fs::read(path).map_err(|e| Stop(2, format!("{}: {e}", path.display())))?,
        Source::Stdin => {
            let mut bytes = vec![];
            std::io::stdin().read_to_end(&mut bytes).map_err(|e| Stop(2, format!("stdin: {e}")))?;
            bytes
        }
    };
    let text = String::from_utf8(bytes).map_err(|_| Stop(2, "the program is not UTF-8 text".into()))?;
    let text = text.strip_prefix('\u{feff}').map(String::from).unwrap_or(text);
    Ok(Script { text, file: if let Source::File(path) = from { Some(path.clone()) } else { None }, pack: None })
}

fn is_view(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name.to_string_lossy().ends_with(".tanda.html"))
}

/// A program that uses this file and does nothing else, to check a view by itself
fn only(path: &Path, set: &Settings) -> Result<String, Stop> {
    let real = |path: &Path| std::fs::canonicalize(path).map_err(|e| Stop(2, format!("{}: {e}", path.display())));
    let (root, file) = (real(&set.root)?, real(path)?);
    let Ok(inside) = file.strip_prefix(&root) else {
        return Err(Stop(2, format!("{} lies outside of the project, and --root says which folder that is", path.display())));
    };
    let parts: Vec<_> = inside.iter().map(|part| part.to_string_lossy()).collect();
    Ok(format!("use {};\n", serde_json::Value::from(parts.join("/"))))
}

fn exit_code(failure: &Failure) -> i32 {
    match failure {
        Failure::Refused(_) => 2,
        Failure::Failed(_) => 1,
    }
}

fn refuse(failure: &Failure, set: &Settings) -> i32 {
    say(failure, set);
    exit_code(failure)
}

/// Gives false when it could not be written.
fn say(failure: &Failure, set: &Settings) -> bool {
    match set.json {
        true => show(&output::failed_json(failure).to_string()),
        false => write(Stream::Err, &output::failed(failure)),
    }
}

/// A line at a time, also when nobody reads any more: that is no reason to end a service.
fn live(line: &str) {
    outlet::line(Stream::Out, format!("{line}\n").into_bytes());
}

/// `stdin` is false when the program itself came from there.
fn run(script: &Script, set: &Settings, stdin: bool) -> Result<i32, Stop> {
    let how = if set.all { Cut::No } else { Cut::Command };
    let job = job("tanda", how);
    time_limit(&job, "tanda", set);
    let end = if set.json {
        let report = run::run(
            script,
            set,
            run::Mode { plan: set.plan, stdin, live: None, late: false, built: false, log_collected: false },
            &job,
            output::data,
        );
        unless_stopped(&job);
        show(&output::json(&report, set.plan).to_string());
        report.end.map(|_| ())
    } else {
        let mode = run::Mode { plan: set.plan, stdin, live: Some(live), late: false, built: false, log_collected: false };
        let report = run::run(script, set, mode, &job, |value| Ok(output::Shown::new(value)));
        unless_stopped(&job);
        let (text, error) = output::text(&report, set.plan, how);
        show(&text);
        write(Stream::Err, &error);
        // Beside the result, so that stdout stays what the program gave.
        if let Some(trace) = &report.trace {
            write(Stream::Err, &output::trace(trace, how));
        }
        report.end.map(|_| ())
    };
    Ok(end.as_ref().err().map_or(0, exit_code))
}

fn build(script: &Script, set: &Settings) -> Result<i32, Stop> {
    let made = match build::build(script, set) {
        Err(build::Wrong::Program(failure)) => return Ok(refuse(&failure, set)),
        Err(build::Wrong::Other(msg)) => return Err(Stop(1, msg)),
        Ok(made) => made,
    };
    for note in &made.notes {
        write(Stream::Err, &format!("note: {note}"));
    }
    let (file, target) = (made.file.display().to_string(), made.target.name());
    show(&if set.json {
        serde_json::json!({"ok": true, "file": file, "bytes": made.bytes, "target": target}).to_string()
    } else {
        format!("{file}: {} bytes, for {target}", made.bytes)
    });
    Ok(0)
}

fn check(from: &Source, set: &Settings) -> Result<i32, Stop> {
    let mut script = source(from)?;
    let messages = |script: &Script| {
        let broken = |panic| vec![tanda_core::Diag::new("P000", Span::default(), format!("error inside of tanda: {panic}"))];
        let mut sources = Sources::new(script.text.clone());
        let diags = run::guarded(|| run::check(&mut sources, script, set).err().unwrap_or_default()).unwrap_or_else(broken);
        (diags, sources)
    };
    if let (true, Source::File(path)) = (set.fix, from) {
        // Only the file that was named is changed. What is wrong in one that it uses is shown.
        let own = |text: &str| {
            let (mut diags, sources) = messages(&Script { text: text.into(), file: script.file.clone(), pack: None });
            diags.retain(|d| d.fix.as_ref().is_some_and(|fix| sources.other(fix.span).is_none()));
            diags
        };
        let fixed = fix::repair(&script.text, own);
        if fixed != script.text {
            // What was cut off in `source` stays in the file.
            let mark = if std::fs::read(path).is_ok_and(|b| b.starts_with(b"\xef\xbb\xbf")) { "\u{feff}" } else { "" };
            fix::replace(path, &format!("{mark}{fixed}")).map_err(|e| Stop(1, format!("{}: {e}", path.display())))?;
            script.text = fixed;
            if !set.json {
                write(Stream::Err, &format!("repaired {}", path.display()));
            }
        }
    }
    let (diags, sources) = messages(&script);
    if !diags.is_empty() {
        return Ok(refuse(&run::problems(diags, &sources), set));
    }
    show(if set.json { r#"{"ok":true}"# } else { "ok" });
    Ok(0)
}

/// The programs in a folder and below it, in order. Links and what begins with a dot are left out.
fn programs(folder: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let mut entries = std::fs::read_dir(folder)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let (path, kind) = (folder.join(entry.file_name()), entry.file_type()?);
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if kind.is_dir() {
            programs(&path, out)?;
        } else if kind.is_file() && path.extension().is_some_and(|e| e == "tanda") {
            out.push(path);
        }
    }
    Ok(())
}

/// What is to be tested, each with its name when there can be several. All of them are read before the first test runs.
fn to_test(from: &[Source]) -> Result<Vec<(Option<String>, Script)>, Stop> {
    let folder = |from: &Source| matches!(from, Source::File(path) if path.is_dir());
    if let [one] = from {
        if !folder(one) {
            return Ok(vec![(None, source(one)?)]);
        }
    }
    let mut files: Vec<PathBuf> = vec![];
    let mut out = vec![];
    for from in from {
        let mut these = vec![];
        match from {
            Source::File(path) if folder(from) => {
                programs(path, &mut these).map_err(|e| Stop(2, format!("{}: {e}", path.display())))?;
                if these.is_empty() {
                    return Err(Stop(2, format!("{} has no .tanda file", path.display())));
                }
            }
            Source::File(path) => these.push(path.clone()),
            other => out.push((Some("-".into()), source(other)?)),
        }
        // `./lib/a.tanda` is `lib/a.tanda`.
        for path in &mut these {
            if let Ok(short) = path.strip_prefix(".") {
                *path = short.to_path_buf();
            }
        }
        these.retain(|path| !files.contains(path));
        files.append(&mut these);
    }
    for path in files {
        let name = path.display().to_string();
        let name = if cfg!(windows) { name.replace('\\', "/") } else { name };
        out.push((Some(name), source(&Source::File(path))?));
    }
    Ok(out)
}

fn test(from: &[Source], set: &Settings) -> Result<i32, Stop> {
    let scripts = to_test(from)?;
    let job = job("tanda", Cut::Command);
    let (mut list, mut refused, mut said) = (vec![], vec![], vec![]);
    for (name, script) in &scripts {
        let done = run::tests(script, set, &job);
        unless_stopped(&job);
        match (done, name) {
            (Err(failure), None) => return Ok(refuse(&failure, set)),
            (Err(mut failure), Some(name)) => {
                failure.of(name);
                // What is wrong in a file that many use is said once.
                if let Failure::Refused(problems) = &mut failure {
                    problems.retain(|problem| !said.contains(problem));
                    said.extend(problems.iter().cloned());
                }
                refused.push(failure);
            }
            (Ok(mut tests), name) => {
                if let Some(name) = name {
                    tests.iter_mut().for_each(|test| test.of(name));
                }
                list.append(&mut tests);
            }
        }
    }
    if set.json {
        show(&output::tested_json(&list, &refused).to_string());
    } else {
        for failure in &refused {
            write(Stream::Err, &output::failed(failure));
        }
        show(&output::tested(&list, refused.len()));
    }
    let failed = list.iter().any(|t| t.problem.is_some()) as i32;
    Ok(refused.iter().map(exit_code).max().unwrap_or(0).max(failed))
}

fn undo(set: &Settings) -> Result<i32, Stop> {
    let job = job("tanda", Cut::Command);
    let done =
        run::guarded(|| run::undo(set, &job)).unwrap_or_else(|panic| Err(Error::new("R010", format!("error inside of tanda: {panic}"))));
    unless_stopped(&job);
    match done {
        Err(error) => {
            let failure = Problem::alone(error).into();
            if say(&failure, set) {
                job.shown();
            }
            Ok(exit_code(&failure))
        }
        Ok(back) => {
            if set.json {
                let list: Vec<_> = back.changes.iter().map(|c| output::change_json(c, false)).collect();
                let mut all = serde_json::json!({"ok": true, "changes": list});
                if let Some(note) = back.note {
                    all["note"] = note.into();
                }
                show(&all.to_string());
            } else {
                show(&tools::undone(&back));
            }
            Ok(0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_read_without_their_mark() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.tanda");
        std::fs::write(&path, "\u{feff}1").unwrap();
        assert!(matches!(source(&Source::File(path.clone())), Ok(script) if script.text == "1"));
        std::fs::write(&path, b"\xff\xfe1\0").unwrap();
        assert!(matches!(source(&Source::File(path)), Err(Stop(2, msg)) if msg.contains("not UTF-8")));
        assert!(matches!(source(&Source::File("/none/x.tanda".into())), Err(Stop(2, _))));
    }
}
