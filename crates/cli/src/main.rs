//! The command `tanda`.
mod args;
mod build;
mod built;
#[cfg(windows)]
mod closing;
mod fix;
mod mcp;
mod output;
mod pack;
mod run;
mod tools;

use args::{Command, Settings, Source};
use output::Cut;
use run::{Failure, Job, Jobs, Problem, Script};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;
use tanda_core::{Error, Sources, Span};

const GUIDE: &str = include_str!("../../../GUIDE.md");

/// Something that kept `tanda` from doing what was asked: one line on stderr, and this exit code.
struct Stop(i32, String);

fn main() {
    // A panic inside of a run is shown as an error of that run.
    std::panic::set_hook(Box::new(|info| {
        if std::env::var_os("RUST_BACKTRACE").is_some() {
            eprintln!("{info}\n{}", std::backtrace::Backtrace::force_capture());
        }
    }));
    if let Some(code) = built::main() {
        std::process::exit(code);
    }
    let words = std::env::args_os().skip(1).map(|arg| arg.into_string());
    let code = words
        .collect::<Result<Vec<_>, _>>()
        .map_err(|arg| format!("the argument {arg:?} is not valid text"))
        .and_then(args::parse)
        .map_err(|msg| Stop(2, msg))
        .and_then(|(command, settings)| start(command, settings))
        .unwrap_or_else(|Stop(code, msg)| {
            write(std::io::stderr(), &format!("tanda: {msg}"));
            code
        });
    std::process::exit(code)
}

/// Writes and ends the line. Nobody reading any more is not an error.
fn write(mut to: impl Write, text: &str) {
    if !text.is_empty() {
        let end = if text.ends_with('\n') { "" } else { "\n" };
        let _ = to.write_all(text.as_bytes()).and_then(|()| to.write_all(end.as_bytes())).and_then(|()| to.flush());
    }
}

fn show(text: &str) {
    write(std::io::stdout().lock(), text)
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
        Command::Help => show(args::USAGE),
        Command::Version => show(concat!("tanda ", env!("CARGO_PKG_VERSION"))),
        Command::Guide => show(GUIDE),
        Command::Builtins(word) => show(&tools::builtins(word.as_deref()).map_err(|msg| Stop(1, msg))?),
        Command::Run(from) => return run(&source(&from)?, &set, from != Source::Stdin),
        Command::Check(from) => return check(&from, &set),
        Command::Test(from) => return test(&source(&from)?, &set),
        Command::Build(from) => return build(&source(&from)?, &set),
        Command::Undo => return undo(&set),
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

/// What Ctrl+C and the end of the terminal or the session do, instead of ending the process at once. The second time it does end at once.
fn on_stop(f: impl Fn() + Send + Sync + 'static) {
    let f = Arc::new(f);
    let called = Arc::new(AtomicBool::new(false));
    let first = move || {
        let first = !called.swap(true, SeqCst);
        if first {
            let f = f.clone();
            // Not on the thread of the handler, which has to notice the second time.
            std::thread::spawn(move || f());
        }
        first
    };
    #[cfg(windows)]
    let closed = first.clone();
    // Without it the process ends at once, which is the usual behavior.
    let _ = ctrlc::set_handler(move || {
        if !first() {
            std::process::exit(130);
        }
    });
    // The system asks the last one first.
    #[cfg(windows)]
    closing::on_close(closed);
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
    on_stop(move || {
        let back = ours.stop();
        // After the last step only the output is missing.
        if !ours.finished() {
            let stays = ours.stays();
            let mut text = match back {
                Err(error) => format!("{name}: stopped; {error}"),
                Ok(()) if stays.saved.is_empty() => format!("{name}: stopped, no file was changed"),
                Ok(()) => format!("{name}: stopped"),
            };
            let more = output::stays(&stays, how);
            if !more.is_empty() {
                text.push('\n');
                text.push_str(&more);
            }
            write(std::io::stderr(), &text);
            std::process::exit(130);
        }
    });
    job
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

fn exit_code(failure: &Failure) -> i32 {
    match failure {
        Failure::Refused(_) => 2,
        Failure::Failed(_) => 1,
    }
}

fn refuse(failure: &Failure, set: &Settings) -> i32 {
    if set.json {
        show(&output::failed_json(failure).to_string());
    } else {
        write(std::io::stderr(), &output::failed(failure));
    }
    exit_code(failure)
}

/// A line at a time, also when nobody reads any more: that is no reason to end a service.
fn live(line: &str) {
    let _ = std::io::stdout().lock().write_all(format!("{line}\n").as_bytes());
}

/// `stdin` is false when the program itself came from there.
fn run(script: &Script, set: &Settings, stdin: bool) -> Result<i32, Stop> {
    let how = if set.all { Cut::No } else { Cut::Command };
    let job = job("tanda", how);
    let end = if set.json {
        let report = run::run(script, set, run::Mode { plan: set.plan, stdin, ..Default::default() }, &job, output::data);
        unless_stopped(&job);
        show(&output::json(&report, set.plan).to_string());
        report.end.map(|_| ())
    } else {
        let mode = run::Mode { plan: set.plan, stdin, live: Some(live), built: false };
        let report = run::run(script, set, mode, &job, |value| Ok(output::Shown::new(value)));
        unless_stopped(&job);
        let (text, error) = output::text(&report, set.plan, how);
        show(&text);
        write(std::io::stderr(), &error);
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
        write(std::io::stderr(), &format!("note: {note}"));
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
                write(std::io::stderr(), &format!("repaired {}", path.display()));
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

fn test(script: &Script, set: &Settings) -> Result<i32, Stop> {
    let job = job("tanda", Cut::Command);
    let done = run::tests(script, set, &job);
    unless_stopped(&job);
    match done {
        Err(failure) => Ok(refuse(&failure, set)),
        Ok(list) => {
            show(&if set.json { output::tested_json(&list).to_string() } else { output::tested(&list) });
            Ok(list.iter().any(|t| t.problem.is_some()) as i32)
        }
    }
}

fn undo(set: &Settings) -> Result<i32, Stop> {
    let job = job("tanda", Cut::Command);
    let done =
        run::guarded(|| run::undo(set, &job)).unwrap_or_else(|panic| Err(Error::new("R010", format!("error inside of tanda: {panic}"))));
    unless_stopped(&job);
    match done {
        Err(error) => Ok(refuse(&Problem::alone(error).into(), set)),
        Ok(list) => {
            if set.json {
                let list: Vec<_> = list.iter().map(|c| output::change_json(c, false)).collect();
                show(&serde_json::json!({"ok": true, "changes": list}).to_string());
            } else {
                show(&tools::undone(&list));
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
