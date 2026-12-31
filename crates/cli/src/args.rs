//! Reads the command line.
use crate::build::image::{Target, TARGETS};
use std::path::PathBuf;
use tanda_core::closest;

#[derive(Debug, PartialEq)]
pub enum Source {
    File(PathBuf),
    Text(String),
    Stdin,
}

#[derive(Debug, PartialEq)]
pub enum Command {
    Run(Source),
    Check(Source),
    /// Files or folders, or one text
    Test(Vec<Source>),
    Build(Source),
    Undo,
    /// Migrations
    Db(Migrate),
    Guide,
    Builtins(Option<String>),
    Mcp,
    Lsp,
    Dap(Option<PathBuf>),
    Wasm {
        file: PathBuf,
        out: PathBuf,
        runtime: Option<PathBuf>,
    },
    /// Not in the help: programs with the page of the IDE start it, not people.
    IdeServer,
    Help,
    Version,
}

/// What `tanda db` shall do
#[derive(Debug, Clone, PartialEq)]
pub struct Migrate {
    pub what: Ask,
    pub url: Option<String>,
    pub folder: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    New(String),
    State,
    /// At most so many
    Up(usize),
    Down(usize),
}

impl Migrate {
    fn parse(words: Vec<String>, set: &mut Settings, url: Option<String>, folder: Option<PathBuf>) -> Result<Migrate, String> {
        let mut words = words.into_iter();
        let what = words.next().unwrap_or_else(|| "state".into());
        let rest: Vec<String> = words.collect();
        let count = |usual: usize| match rest.as_slice() {
            [] => Ok(usual),
            [n] => n.parse().ok().filter(|n| *n > 0).ok_or(format!("tanda db {what} takes how many, and not {n}")),
            _ => Err(format!("too many arguments: {}", rest[1])),
        };
        let what = match what.as_str() {
            "new" if !rest.is_empty() => Ask::New(rest.join("_")),
            "new" => return Err("tanda db new needs a name, such as: tanda db new add_email".into()),
            "state" if rest.is_empty() => Ask::State,
            "plan" => {
                set.plan = true;
                Ask::Up(count(usize::MAX)?)
            }
            "up" => Ask::Up(count(usize::MAX)?),
            "down" => Ask::Down(count(1)?),
            _ => return Err("after db comes new NAME, state, plan, up or down".into()),
        };
        Ok(Migrate { what, url, folder: folder.unwrap_or_else(|| "migrations".into()) })
    }
}

/// What the user allows for programs, the network, listening, variables or libraries. None is nothing, and an empty list is everything.
pub type Grant = Option<Vec<String>>;

/// What only `tanda build` asks for
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Order {
    pub out: Option<PathBuf>,
    pub target: Option<Target>,
    /// The `tanda` of the other system
    pub runtime: Option<PathBuf>,
    pub own_folder: bool,
    pub no_console: bool,
    pub icon: Option<PathBuf>,
    pub name: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub root: PathBuf,
    pub read: Vec<PathBuf>,
    pub write: Vec<PathBuf>,
    pub read_only: bool,
    pub exec: Grant,
    pub net: Grant,
    pub listen: Grant,
    pub env: Grant,
    pub lib: Grant,
    pub window: bool,
    pub sound: bool,
    pub plan: bool,
    pub json: bool,
    /// The result says what the run touched.
    pub trace: bool,
    pub all: bool,
    pub fix: bool,
    /// None is no limit.
    pub seconds: Option<u64>,
    /// None is no limit.
    pub steps: Option<u64>,
    /// In MB. None is no limit.
    pub memory: Option<u64>,
    /// Requests that a server may work on at once. 0 and 1 are one at a time.
    pub workers: usize,
    /// What stands after `--`, for the program
    pub args: Vec<String>,
    /// Runs programs as code of the processor. Not in the help yet: it is only tried here and there.
    pub native: bool,
    /// The same with code that LLVM makes, by an installed `clang`. Not in the help either.
    pub llvm: bool,
    /// The code of LLVM when it was made before, and else the own code while it is made
    pub llvm_auto: bool,
    /// The code of LLVM without counting steps and with whatever bits a NaN has
    pub release: bool,
    /// Whole numbers wrap in the code of `--llvm --release`
    pub wrap_overflow: bool,
    /// Of a built program: the code that `tanda build --llvm` put into it
    pub code: Option<std::sync::Arc<[u8]>>,
    /// Starts the program again when one of its files is saved
    pub watch: bool,
    /// Only for the server: agents may read what is open in the IDE.
    pub ide: bool,
    pub build: Order,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            root: ".".into(),
            read: vec![],
            write: vec![],
            read_only: false,
            exec: None,
            net: None,
            listen: None,
            env: None,
            lib: None,
            window: false,
            sound: false,
            plan: false,
            json: false,
            trace: false,
            all: false,
            fix: false,
            seconds: Some(60),
            steps: None,
            memory: Some(4096),
            workers: 0,
            args: vec![],
            native: false,
            llvm: false,
            llvm_auto: false,
            release: false,
            wrap_overflow: false,
            code: None,
            watch: false,
            ide: false,
            build: Order::default(),
        }
    }
}

const COMMANDS: &[&str] =
    &["check", "test", "plan", "build", "undo", "db", "guide", "builtins", "mcp", "lsp", "dap", "wasm", "ide-server", "help"];
const OPTIONS: &[&str] = &[
    "--root",
    "--allow-read",
    "--allow-write",
    "--read-only",
    "--allow-exec",
    "--allow-net",
    "--allow-listen",
    "--allow-env",
    "--allow-lib",
    "--allow-window",
    "--allow-sound",
    "--plan",
    "--json",
    "--trace",
    "--all",
    "--fix",
    "--release",
    "--wrap-overflow",
    "--seconds",
    "--steps",
    "--watch",
    "--memory",
    "--workers",
    "--ide",
    "-o",
    "--out",
    "--target",
    "--runtime",
    "--own-folder",
    "--no-console",
    "--icon",
    "--name",
    "--app-version",
    "--help",
    "--version",
];

pub const USAGE: &str = "\
tanda FILE             run a program (- reads it from stdin)
tanda -e 'CODE'        run this text
tanda FILE -- a b      run it with arguments: args() gives them, and stdin() what is piped in
tanda plan FILE        show what it would change, as diffs, and write nothing (also --plan)
tanda check FILE       only check it; --fix applies the repairs that the messages propose
tanda test FILE...     run its tests, or those of all programs in a folder; what they change in files is taken back
tanda build FILE       make one file that runs without tanda (-o NAME says which); --llvm optimizes it with clang
tanda undo             take back the last run that wrote files
tanda db up            run the migrations that a database does not have yet: files of SQL in migrations/.
                       new NAME makes one, state says what has run, plan shows the SQL, down takes back the last.
                       --url says which database, or DATABASE_URL; --folder DIR another folder
tanda guide            the language, for agents
tanda builtins [WORD]  the functions and methods
tanda mcp              serve the tools 'tanda' and 'tanda_undo' over stdio; --ide adds a look at what the IDE has open
tanda lsp              serve an editor over stdio (Language Server Protocol)
tanda dap [FILE]       serve a debugger over stdio (Debug Adapter Protocol)
tanda wasm FILE -o DIR bundle FILE with the WebAssembly browser runtime (--runtime PATH)

A program reads and writes inside the project folder and nothing else, unless you say so:
  --root DIR           the project folder (default: this one)
  --allow-read DIR     read there too        --allow-write DIR   write there too
  --read-only          write nothing
  --allow-exec[=a,b]   start programs        --allow-net[=hosts] reach the network
  --allow-env[=names]  environment variables --allow-lib[=names] call libraries of the system:
                                             allowing a library is allowing everything
  --allow-listen[=80]  wait for connections: 80 is only for this computer, 0.0.0.0:80 for all who reach it
  --allow-window       open windows; a game also takes --seconds 0
  --allow-sound        play sound
Other options:
  --json               the result as one JSON object
  --trace              also what the run read, wrote, started, reached and asked for, and how long it took
  --all                do not cut long results
  --seconds N          time limit (default 60); 0 is none, and lines come out as they are printed
  --watch              start again when a file of the program is saved; pages that are open follow. No time limit
  --steps N            limit on calls, turns of loops and work on big data, the same on every computer
  --memory MB          limit on all that the program holds (default 4096); 0 is none
  --workers N          a server may answer N requests at once, those whose handlers change nothing (default 1)

With tanda build, the options above say what the built program may do. It cannot get more later, and NAME --tanda-needs shows it.
  -o NAME              the file to make; for Windows it ends in .exe
  --own-folder         its project folder is the one it lies in, and not the current one
  --no-console         for Windows: no console window. Errors come in a window
  --icon FILE.ico      for Windows
  --name TEXT          what messages and Windows call it
  --app-version 1.2.3  its version
  --target SYSTEM      windows-x64, linux-x64 or linux-arm64
  --runtime FILE       the tanda of that system, of this version. Nothing is downloaded
";

/// `Err` is one line for the user.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<(Command, Settings), String> {
    let mut args = args.into_iter();
    let mut set = Settings::default();
    let mut words: Vec<String> = vec![];
    let mut code: Option<String> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut runtime: Option<PathBuf> = None;
    let mut open_grant: Option<String> = None;
    let mut url: Option<String> = None;
    let mut folder: Option<PathBuf> = None;
    let mut timed = false;

    while let Some(arg) = args.next() {
        if arg == "--" {
            set.args.extend(args.by_ref());
            break;
        }
        if arg == "-e" {
            let text = args.next().ok_or("-e needs the text of a program")?;
            if code.replace(text).is_some() {
                return Err("-e can be given once".into());
            }
            continue;
        }
        if arg == "-o" {
            let name = args.next().filter(|name| !name.is_empty()).ok_or("-o needs the name of a file")?;
            out_dir = Some(name.into());
            continue;
        }
        if !arg.starts_with('-') || arg == "-" {
            words.push(arg);
            continue;
        }
        let (name, value) = match arg.split_once('=') {
            Some((name, value)) => (name.to_string(), Some(value.to_string())),
            None => (arg, None),
        };
        let mut needs = |what: &str| -> Result<String, String> {
            value.clone().or_else(|| args.next()).filter(|v| !v.is_empty()).ok_or(format!("{name} needs {what}"))
        };
        match name.as_str() {
            "--root" => set.root = needs("a folder")?.into(),
            "--url" => url = Some(needs("a database")?),
            "--folder" => folder = Some(needs("a folder")?.into()),
            "-o" | "--out" => out_dir = Some(needs("an output folder")?.into()),
            "--runtime" => runtime = Some(needs("a file")?.into()),
            "--target" => {
                let text = needs("a system")?;
                let known = || TARGETS.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(", ");
                let target =
                    TARGETS.iter().find(|(name, _)| *name == text).ok_or_else(|| format!("no system {text}; there are {}", known()))?;
                set.build.target = Some(target.1);
            }
            "--icon" => set.build.icon = Some(needs("a file")?.into()),
            "--name" => set.build.name = Some(needs("a name")?),
            "--app-version" => set.build.version = Some(needs("a version")?),
            "--allow-read" => set.read.push(needs("a folder")?.into()),
            "--allow-write" => set.write.push(needs("a folder")?.into()),
            "--seconds" => {
                let text = needs("a number")?;
                let seconds: u64 = text.parse().map_err(|_| format!("--seconds needs a whole number from 0, not {text}"))?;
                set.seconds = Some(seconds).filter(|n| *n > 0);
                timed = true;
            }
            "--steps" => {
                let text = needs("a number")?;
                let steps = text.parse().ok().filter(|n| *n > 0).ok_or(format!("--steps needs a whole number from 1, not {text}"))?;
                set.steps = Some(steps);
            }
            "--workers" => {
                let text = needs("a number")?;
                let workers = text.parse().ok().filter(|n| (1..=64).contains(n));
                set.workers = workers.ok_or(format!("--workers needs a whole number from 1 to 64, not {text}"))?;
            }
            "--memory" => {
                let text = needs("a number of MB")?;
                let memory: u64 = text.parse().map_err(|_| format!("--memory needs a whole number of MB from 0, not {text}"))?;
                set.memory = Some(memory).filter(|n| *n > 0);
            }
            "--allow-exec" | "--allow-net" | "--allow-listen" | "--allow-env" | "--allow-lib" => {
                let grant = match name.as_str() {
                    "--allow-exec" => &mut set.exec,
                    "--allow-net" => &mut set.net,
                    "--allow-listen" => &mut set.listen,
                    "--allow-env" => &mut set.env,
                    _ => &mut set.lib,
                };
                match value {
                    None => {
                        *grant = Some(vec![]);
                        open_grant = Some(name);
                    }
                    Some(list) => {
                        let names: Vec<String> = list.split(',').map(str::trim).filter(|n| !n.is_empty()).map(String::from).collect();
                        if names.is_empty() {
                            return Err(format!("{name}= needs names; without = it allows everything"));
                        }
                        match grant {
                            None => *grant = Some(names),
                            Some(old) if old.is_empty() => {}
                            Some(old) => old.extend(names),
                        }
                    }
                }
            }
            _ if value.is_some() && OPTIONS.contains(&name.as_str()) => return Err(format!("{name} takes no value")),
            "--read-only" => set.read_only = true,
            "--allow-window" => set.window = true,
            "--allow-sound" => set.sound = true,
            "--plan" => set.plan = true,
            "--json" => set.json = true,
            "--trace" => set.trace = true,
            "--all" => set.all = true,
            "--fix" => set.fix = true,
            "--release" => set.release = true,
            "--wrap-overflow" => set.wrap_overflow = true,
            "--native" => set.native = true,
            "--llvm" => (set.native, set.llvm) = (true, true),
            "--llvm-auto" => (set.native, set.llvm_auto) = (true, true),
            "--watch" => set.watch = true,
            "--ide" => set.ide = true,
            "--own-folder" => set.build.own_folder = true,
            "--no-console" => set.build.no_console = true,
            "--help" | "-h" => return Ok((Command::Help, set)),
            "--version" | "-V" => return Ok((Command::Version, set)),
            _ => {
                let near = closest(&name, OPTIONS.iter().copied()).map(|n| format!(", did you mean {n}?")).unwrap_or_default();
                return Err(format!("unknown option {name}{near}"));
            }
        }
    }

    let command = match words.first() {
        Some(word) if COMMANDS.contains(&word.as_str()) => words.remove(0),
        Some(word) if set.native && word == "run" => words.remove(0),
        _ => "run".into(),
    };
    if command == "db" && code.is_none() {
        let words = std::mem::take(&mut words);
        let ask = Migrate::parse(words, &mut set, url, folder)?;
        if set.json && ask.what != Ask::State {
            return Err("--json goes with tanda db state".into());
        }
        return Ok((Command::Db(ask), set));
    }
    if url.is_some() || folder.is_some() {
        return Err("--url and --folder go with tanda db".into());
    }
    let takes = match command.as_str() {
        "run" | "check" | "plan" | "build" | "builtins" | "dap" | "wasm" => 1,
        // After an option without names it is probably one of them: `--allow-exec git a.tanda` must not allow everything.
        "test" if open_grant.is_none() || words.iter().all(|word| word.ends_with(".tanda")) => usize::MAX,
        "test" => 1,
        _ => 0,
    };
    if words.len() > takes || (code.is_some() && !words.is_empty()) {
        let extra = words.last().map_or("", String::as_str);
        return Err(match open_grant {
            Some(grant) => format!("too many arguments: {extra}. To allow only some, write {grant}=NAME"),
            None if words.len() > takes && matches!(command.as_str(), "run" | "plan") => {
                format!("too many arguments: {extra}. What is for the program stands after --, and args() gives it")
            }
            None => format!("too many arguments: {extra}"),
        });
    }
    let more = if command == "test" && words.len() > 1 { words.split_off(1) } else { vec![] };
    let word = words.pop();
    let mut source = || match (code.take(), word.as_deref()) {
        (Some(code), _) => Ok(Source::Text(code)),
        (None, Some("-")) => Ok(Source::Stdin),
        (None, Some(file)) => Ok(Source::File(file.into())),
        (None, None) if command == "run" => Err("give a FILE, -e 'CODE' or a command; tanda --help lists them".to_string()),
        (None, None) => Err(format!("tanda {command} needs a FILE, - or -e 'CODE'")),
    };
    let command = match command.as_str() {
        "run" => Command::Run(source()?),
        "plan" => {
            set.plan = true;
            Command::Run(source()?)
        }
        "check" => Command::Check(source()?),
        "test" => {
            let of = |word: String| if word == "-" { Source::Stdin } else { Source::File(word.into()) };
            Command::Test(std::iter::once(source()?).chain(more.into_iter().map(of)).collect())
        }
        "build" => {
            set.build.out = out_dir.take();
            set.build.runtime = runtime.take();
            Command::Build(source()?)
        }
        "builtins" => Command::Builtins(word),
        "undo" => Command::Undo,
        "guide" => Command::Guide,
        "mcp" => Command::Mcp,
        "lsp" => Command::Lsp,
        "dap" => Command::Dap(word.map(PathBuf::from)),
        "wasm" => {
            let file = word.map(PathBuf::from).ok_or("tanda wasm needs a FILE")?;
            let out = out_dir.take().ok_or("tanda wasm needs -o DIR")?;
            Command::Wasm { file, out, runtime: runtime.take() }
        }
        "ide-server" => Command::IdeServer,
        _ => Command::Help,
    };
    if code.is_some() {
        return Err("-e goes with running, check, test, plan or build".into());
    }
    if set.fix && !matches!(command, Command::Check(Source::File(_))) {
        return Err("--fix goes with: tanda check --fix FILE".into());
    }
    if set.plan && !matches!(command, Command::Run(_) | Command::Mcp) {
        return Err("--plan goes with running a program".into());
    }
    if !set.args.is_empty() && !matches!(command, Command::Run(_) | Command::Test(_)) {
        return Err("arguments after -- go with running or testing a program".into());
    }
    // It takes a check away, so both options that it stands on have to be written too. `--llvm-auto` runs a program one way the first
    // time and another way later, and only one of them would wrap.
    if set.wrap_overflow && !(set.release && set.llvm && !set.llvm_auto) {
        return Err("--wrap-overflow goes with --llvm --release, both written out".into());
    }
    if set.release && !(set.llvm || set.llvm_auto) {
        return Err("--release goes with --llvm".into());
    }
    if set.release && !matches!(command, Command::Run(_) | Command::Build(_)) {
        return Err("--release goes with running a program or with tanda build".into());
    }
    // Its code is not stopped by a change of a file, and only the end of the process ends it at its time.
    if set.release && set.watch {
        return Err("--release goes with one run: leave out --watch".into());
    }
    if set.release && set.steps.is_some() {
        return Err("--release does not count steps: leave out --steps".into());
    }
    if set.llvm_auto && matches!(command, Command::Build(_)) {
        return Err("--llvm-auto goes with running a program: tanda build takes --llvm".into());
    }
    let built_with_llvm = set.llvm && matches!(command, Command::Build(_));
    if set.native && !built_with_llvm && !matches!(command, Command::Run(_) | Command::Test(_)) {
        return Err(format!("{} goes with running or testing a program", if set.llvm { "--llvm" } else { "--native" }));
    }
    if set.workers > 0 && (!matches!(command, Command::Run(_)) || set.watch || set.steps.is_some()) {
        return Err("--workers goes with running a program, and not with --watch or --steps".into());
    }
    if set.watch {
        if !matches!(command, Command::Run(Source::File(_))) || set.plan || set.json {
            return Err("--watch goes with running a FILE, and not with --plan or --json".into());
        }
        if !timed {
            set.seconds = None;
        }
    }
    if set.build != Order::default() && !matches!(command, Command::Build(_)) {
        return Err("-o, --target, --runtime, --own-folder, --no-console, --icon, --name and --app-version go with tanda build".into());
    }
    if matches!(command, Command::Build(_)) && set.all {
        return Err("--all does not go with tanda build: a built program shows everything".into());
    }
    if command == Command::Mcp && (set.json || set.all) {
        return Err("--json and --all do not go with tanda mcp".into());
    }
    if set.ide && command != Command::Mcp {
        return Err("--ide goes with: tanda mcp --ide".into());
    }
    if (out_dir.is_some() || runtime.is_some()) && !matches!(command, Command::Wasm { .. } | Command::Build(_)) {
        return Err("-o and --runtime go with tanda build or tanda wasm".into());
    }
    Ok((command, set))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &[&str]) -> Result<(Command, Settings), String> {
        parse(line.iter().map(|s| s.to_string()))
    }
    fn file(name: &str) -> Source {
        Source::File(name.into())
    }

    #[test]
    fn finds_the_command() {
        assert_eq!(read(&["a.tanda"]).unwrap().0, Command::Run(file("a.tanda")));
        assert_eq!(read(&["-"]).unwrap().0, Command::Run(Source::Stdin));
        assert_eq!(read(&["-e", "--1"]).unwrap().0, Command::Run(Source::Text("--1".into())));
        assert_eq!(read(&["--json", "check", "a.tanda"]).unwrap().0, Command::Check(file("a.tanda")));
        assert_eq!(read(&["test", "-e", "1"]).unwrap().0, Command::Test(vec![Source::Text("1".into())]));
        assert_eq!(read(&["test", "a.tanda", "lib"]).unwrap().0, Command::Test(vec![file("a.tanda"), file("lib")]));
        assert_eq!(read(&["test", "--allow-exec", "a.tanda", "b.tanda"]).unwrap().1.exec, Some(vec![]));
        assert_eq!(read(&["builtins"]).unwrap().0, Command::Builtins(None));
        assert_eq!(read(&["builtins", "map"]).unwrap().0, Command::Builtins(Some("map".into())));
        assert_eq!(read(&["./check"]).unwrap().0, Command::Run(file("./check")));
        assert_eq!(read(&["mcp", "--root", "x"]).unwrap().0, Command::Mcp);
        assert_eq!(read(&["lsp"]).unwrap().0, Command::Lsp);
        assert_eq!(read(&["ide-server"]).unwrap().0, Command::IdeServer);
        assert_eq!(read(&["-h", "nonsense"]).unwrap().0, Command::Help);
    }

    #[test]
    fn plan_is_an_option_too() {
        for line in [&["plan", "a.tanda"][..], &["a.tanda", "--plan"], &["--plan", "a.tanda"]] {
            let (command, set) = read(line).unwrap();
            assert_eq!((command, set.plan), (Command::Run(file("a.tanda")), true));
        }
    }

    #[test]
    fn what_to_build() {
        let (command, set) = read(&["build", "a.tanda", "-o", "b", "--allow-net=x.org", "--target=linux-x64", "--name", "B c"]).unwrap();
        assert_eq!((command, set.net), (Command::Build(file("a.tanda")), Some(vec!["x.org".into()])));
        let order = Order { out: Some("b".into()), target: Some(Target::LinuxX64), name: Some("B c".into()), ..Order::default() };
        assert_eq!(set.build, order);
        assert_eq!(read(&["build", "-e", "1"]).unwrap().0, Command::Build(Source::Text("1".into())));
    }

    #[test]
    fn arguments_of_the_program() {
        let (command, set) = read(&["a.tanda", "--json", "--", "x y", "--plan", "", "--", "-e"]).unwrap();
        assert_eq!(command, Command::Run(file("a.tanda")));
        assert!(set.json && !set.plan);
        assert_eq!(set.args, ["x y", "--plan", "", "--", "-e"]);
        assert_eq!(read(&["-e", "1", "--", "a"]).unwrap().1.args, ["a"]);
        assert_eq!(read(&["test", "a", "--", "a"]).unwrap().1.args, ["a"]);
        assert!(read(&["a", "--"]).unwrap().1.args.is_empty());
    }

    #[test]
    fn native_is_there_and_not_told() {
        for line in [&["--native", "a"][..], &["run", "--native", "a"], &["a", "--native"]] {
            let (command, set) = read(line).unwrap();
            assert_eq!((command, set.native), (Command::Run(file("a")), true));
        }
        assert!(!read(&["a"]).unwrap().1.native);
        assert!(!read(&["--native", "a"]).unwrap().1.llvm);
        let (command, set) = read(&["run", "--llvm", "a"]).unwrap();
        assert_eq!((command, set.native, set.llvm), (Command::Run(file("a")), true, true));
        assert!(!USAGE.contains("native"));
    }

    #[test]
    fn grants() {
        let set = |line: &[&str]| read(line).unwrap().1;
        assert_eq!(set(&["a"]).exec, None);
        assert_eq!(set(&["--allow-exec", "a"]).exec, Some(vec![]));
        assert_eq!(set(&["--allow-exec=git, cargo", "--allow-exec=npm", "a"]).exec, Some(vec!["git".into(), "cargo".into(), "npm".into()]));
        assert!(set(&["--allow-window", "a"]).window && !set(&["a"]).window);
        assert!(set(&["--allow-sound", "a"]).sound && !set(&["--allow-window", "a"]).sound);
        // Everything stays everything, in both orders
        assert_eq!(set(&["--allow-net", "--allow-net=x.org", "a"]).net, Some(vec![]));
        assert_eq!(set(&["--allow-net=x.org", "--allow-net", "a"]).net, Some(vec![]));
        assert_eq!(set(&["--allow-read", "x", "--allow-read=y", "a"]).read, [PathBuf::from("x"), "y".into()]);
        assert_eq!((set(&["a"]).lib, set(&["--allow-lib=user32,./x.so", "a"]).lib), (None, Some(vec!["user32".into(), "./x.so".into()])));
        assert_eq!(
            (set(&["a"]).listen, set(&["--allow-listen=80,0.0.0.0:0", "a"]).listen),
            (None, Some(vec!["80".into(), "0.0.0.0:0".into()]))
        );
        assert_eq!(set(&["--allow-env=HOME", "--seconds", "5", "a"]).seconds, Some(5));
        assert_eq!(set(&["a"]).seconds, Some(60));
        assert_eq!(set(&["--seconds=0", "a"]).seconds, None);
        assert_eq!(set(&["--seconds", "18446744073709551615", "a"]).seconds, Some(u64::MAX));
        assert_eq!((set(&["--steps", "5000", "a"]).steps, set(&["a"]).steps), (Some(5000), None));
    }

    #[test]
    fn explains_mistakes() {
        for (line, part) in [
            (&[][..], "give a FILE"),
            (&["a", "b"], "stands after --"),
            (&["check", "a", "--", "x"], "go with running"),
            (&["undo", "--", "x"], "go with running"),
            (&["--", "a"], "give a FILE"),
            (&["--allow-exec", "git", "a"], "--allow-exec=NAME"),
            (&["test", "--allow-exec", "git", "a.tanda"], "--allow-exec=NAME"),
            (&["test", "-e", "1", "a"], "too many"),
            (&["--allow-exec=", "a"], "needs names"),
            (&["--allow-lib=", "a"], "needs names"),
            (&["--jsno", "a"], "did you mean --json?"),
            (&["--json=1", "a"], "takes no value"),
            (&["--allow-window=a", "a"], "takes no value"),
            (&["--allow-sound=a", "a"], "takes no value"),
            (&["--seconds", "-1", "a"], "from 0"),
            (&["--seconds", "18446744073709551616", "a"], "from 0"),
            (&["--seconds"], "needs a number"),
            (&["--steps", "0", "a"], "from 1"),
            (&["--steps=many", "a"], "not many"),
            (&["--workers", "0", "a"], "from 1 to 64"),
            (&["--workers", "65", "a"], "from 1 to 64"),
            (&["--workers=4", "--steps", "5", "a"], "not with"),
            (&["--workers=4", "test", "a"], "running a program"),
            (&["--root"], "needs a folder"),
            (&["-e"], "needs the text"),
            (&["-e", "1", "-e", "2"], "once"),
            (&["-e", "1", "a"], "too many"),
            (&["-e", "1", "undo"], "-e goes with"),
            (&["check"], "needs a FILE"),
            (&["check", "--fix", "-"], "--fix goes with"),
            (&["a", "--fix"], "--fix goes with"),
            (&["undo", "--plan"], "--plan goes with"),
            (&["check", "--native", "a"], "--native goes with"),
            (&["check", "--llvm", "a"], "--llvm goes with"),
            (&["build", "--native", "a"], "--native goes with"),
            (&["--release", "a"], "--release goes with --llvm"),
            (&["--wrap-overflow", "a"], "--wrap-overflow goes with --llvm --release"),
            (&["--llvm", "--wrap-overflow", "a"], "--wrap-overflow goes with"),
            (&["--release", "--wrap-overflow", "a"], "--wrap-overflow goes with"),
            (&["--llvm-auto", "--release", "--wrap-overflow", "a"], "--wrap-overflow goes with"),
            (&["--llvm", "--llvm-auto", "--release", "--wrap-overflow", "a"], "--wrap-overflow goes with"),
            (&["test", "--llvm", "--release", "a"], "--release goes with running"),
            (&["--llvm", "--release", "--watch", "a"], "--release goes with one run"),
            (&["--llvm", "--release", "--steps", "5", "a"], "does not count steps"),
            (&["mcp", "--all"], "do not go with tanda mcp"),
            (&["mcp", "x"], "too many"),
            (&["a", "--ide"], "--ide goes with"),
            (&["build"], "needs a FILE"),
            (&["build", "a", "-o"], "-o needs"),
            (&["build", "a", "-o", ""], "-o needs"),
            (&["a", "-o", "b"], "go with tanda build"),
            (&["a", "--own-folder"], "go with tanda build"),
            (&["build", "a", "--target", "macos"], "there are windows-x64, linux-x64, linux-arm64"),
            (&["build", "a", "--no-console=1"], "takes no value"),
            (&["build", "a", "--all"], "shows everything"),
            (&["build", "a", "--plan"], "--plan goes with"),
            (&["build", "a", "--", "x"], "go with running"),
        ] {
            let message = read(line).unwrap_err();
            assert!(message.contains(part), "{line:?}: {message}");
        }
    }
}
