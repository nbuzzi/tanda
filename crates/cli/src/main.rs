//! The command `tanda`.
mod args;
mod fix;
mod mcp;
mod output;
mod run;
mod tools;

use args::{Command, Settings, Source};
use output::Cut;
use run::{Failure, Job, Jobs, Problem};
use std::io::{Read, Write};
use std::sync::Arc;
use tanda_core::{closest, Error, Span};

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
    let folders = std::iter::once(&mut set.root).chain(&mut set.read).chain(&mut set.write);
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
        Command::Run(from) => return run(&from, &set),
        Command::Check(from) => return check(&from, &set),
        Command::Test(from) => return test(&from, &set),
        Command::Fmt(from) => return fmt(&from, &set),
        Command::Undo => return undo(&set),
        Command::Lsp => return tanda_lsp::serve(std::io::stdin(), std::io::stdout()).map_err(|e| Stop(1, e.to_string())),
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

/// What Ctrl+C and the end of the terminal or the session do, instead of ending the process at once.
fn on_stop(f: impl FnMut() + Send + 'static) {
    // Without it the process ends at once, which is the usual behavior.
    let _ = ctrlc::set_handler(f);
}

fn job() -> Arc<Job> {
    let job = Arc::new(Job::default());
    let ours = job.clone();
    on_stop(move || {
        let back = ours.stop();
        // After the last step only the output is missing.
        if !ours.finished() {
            write(std::io::stderr(), &back.map_or_else(|error| error.to_string(), |()| "tanda: stopped, no file was changed".into()));
            std::process::exit(130);
        }
    });
    job
}

fn source(from: &Source) -> Result<String, Stop> {
    let bytes = match from {
        Source::Text(text) => return Ok(text.clone()),
        Source::File(path) => std::fs::read(path).map_err(|e| Stop(2, format!("{}: {e}", path.display())))?,
        Source::Stdin => {
            let mut bytes = vec![];
            std::io::stdin().read_to_end(&mut bytes).map_err(|e| Stop(2, format!("stdin: {e}")))?;
            bytes
        }
    };
    let text = String::from_utf8(bytes).map_err(|_| Stop(2, "the program is not UTF-8 text".into()))?;
    Ok(text.strip_prefix('\u{feff}').map(String::from).unwrap_or(text))
}

fn exit_code(failure: &Failure) -> i32 {
    match failure {
        Failure::Refused(_) => 2,
        Failure::Failed(_) => 1,
    }
}

/// How errors call the program, if they are to say it
fn file_name(from: &Source, set: &Settings) -> Option<String> {
    set.file_names.then(|| match from {
        Source::File(path) => path.display().to_string(),
        Source::Text(_) => "-e".into(),
        Source::Stdin => "-".into(),
    })
}

fn refuse(failure: &Failure, file: Option<&str>, set: &Settings) -> i32 {
    if set.json {
        show(&output::failed_json(failure).to_string());
    } else {
        write(std::io::stderr(), &output::failed(failure, file));
    }
    exit_code(failure)
}

fn run(from: &Source, set: &Settings) -> Result<i32, Stop> {
    let source = &source(from)?;
    // Not when the program itself came from there
    let stdin = *from != Source::Stdin;
    let job = job();
    let end = if set.json {
        let report = run::run(source, set, run::Mode { plan: set.plan, stdin }, &job, output::data);
        show(&output::json(&report, set.plan).to_string());
        report.end.map(|_| ())
    } else {
        let report = run::run(source, set, run::Mode { plan: set.plan, stdin }, &job, |value| Ok(output::Shown::new(value)));
        let (text, error) = output::text(&report, set.plan, if set.all { Cut::No } else { Cut::Command }, file_name(from, set).as_deref());
        show(&text);
        write(std::io::stderr(), &error);
        report.end.map(|_| ())
    };
    Ok(end.as_ref().err().map_or(0, exit_code))
}

fn check(from: &Source, set: &Settings) -> Result<i32, Stop> {
    let mut text = source(from)?;
    let messages = |text: &str| {
        let broken = |panic| vec![tanda_core::Diag::new("P000", Span::default(), format!("error inside of tanda: {panic}"))];
        run::guarded(|| run::check(text).err().unwrap_or_default()).unwrap_or_else(broken)
    };
    if let (true, Source::File(path)) = (set.fix, from) {
        let fixed = fix::repair(&text, messages);
        if fixed != text {
            save(path, &fixed)?;
            text = fixed;
            if !set.json {
                write(std::io::stderr(), &format!("repaired {}", path.display()));
            }
        }
    }
    let diags = messages(&text);
    if !diags.is_empty() {
        return Ok(refuse(&run::problems(diags, &text), file_name(from, set).as_deref(), set));
    }
    show(if set.json { r#"{"ok":true}"# } else { "ok" });
    Ok(0)
}

/// Puts a new text into the file of a program. The mark that was cut off in `source` stays.
fn save(path: &std::path::Path, text: &str) -> Result<(), Stop> {
    let mark = if std::fs::read(path).is_ok_and(|b| b.starts_with(b"\xef\xbb\xbf")) { "\u{feff}" } else { "" };
    fix::replace(path, &format!("{mark}{text}")).map_err(|e| Stop(1, format!("{}: {e}", path.display())))
}

/// Formats the file, or shows the new text when the program is not one.
fn fmt(from: &Source, set: &Settings) -> Result<i32, Stop> {
    let text = source(from)?;
    let broken = |panic| Err(vec![tanda_core::Diag::new("P000", Span::default(), format!("error inside of tanda: {panic}"))]);
    let new = match run::guarded(|| tanda_syntax::format(&text)).unwrap_or_else(broken) {
        Ok(new) => new,
        Err(diags) => return Ok(refuse(&run::problems(diags, &text), file_name(from, set).as_deref(), set)),
    };
    let changes = new != text;
    let bad = set.check && changes;
    match from {
        Source::File(path) if changes && !set.check => save(path, &new)?,
        _ => {}
    }
    if set.json {
        let mut out = serde_json::json!({"ok": !bad, "formatted": !changes});
        if !set.check && !matches!(from, Source::File(_)) {
            out["text"] = new.into();
        }
        show(&out.to_string());
    } else {
        match from {
            _ if bad => write(std::io::stderr(), "not formatted; tanda fmt FILE does it"),
            Source::File(path) if changes => show(&format!("formatted {}", path.display())),
            Source::Text(_) | Source::Stdin if !set.check => show(&new),
            _ => show("ok"),
        }
    }
    Ok(bad as i32)
}

fn test(from: &Source, set: &Settings) -> Result<i32, Stop> {
    let file = file_name(from, set);
    match run::tests(&source(from)?, set, &job()) {
        Err(failure) => Ok(refuse(&failure, file.as_deref(), set)),
        Ok((list, names)) => {
            if let Some(name) = set.only.iter().find(|only| !names.contains(only)) {
                let near = closest(name, names.iter().map(String::as_str)).map(|n| format!(", did you mean \"{n}\"?")).unwrap_or_default();
                return Err(Stop(2, format!("no test \"{name}\"{near}")));
            }
            show(&if set.json { output::tested_json(&list).to_string() } else { output::tested(&list, file.as_deref()) });
            Ok(list.iter().any(|t| t.problem.is_some()) as i32)
        }
    }
}

fn undo(set: &Settings) -> Result<i32, Stop> {
    let done =
        run::guarded(|| run::undo(set, &job())).unwrap_or_else(|panic| Err(Error::new("R010", format!("error inside of tanda: {panic}"))));
    match done {
        Err(error) => Ok(refuse(&Problem::error(error, "").into(), None, set)),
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
        assert!(matches!(source(&Source::File(path.clone())), Ok(text) if text == "1"));
        std::fs::write(&path, b"\xff\xfe1\0").unwrap();
        assert!(matches!(source(&Source::File(path)), Err(Stop(2, msg)) if msg.contains("not UTF-8")));
        assert!(matches!(source(&Source::File("/none/x.tanda".into())), Err(Stop(2, _))));
    }
}
