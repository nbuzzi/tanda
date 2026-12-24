//! Reads the command line.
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
    Test(Source),
    Fmt(Source),
    Undo,
    Guide,
    Builtins(Option<String>),
    Mcp,
    Lsp,
    /// Not in the help: programs with the page of the IDE start it, not people.
    IdeServer,
    Help,
    Version,
}

/// What the user allows for programs, the network or variables. None is nothing, and an empty list is everything.
pub type Grant = Option<Vec<String>>;

#[derive(Debug, PartialEq)]
pub struct Settings {
    pub root: PathBuf,
    pub read: Vec<PathBuf>,
    pub write: Vec<PathBuf>,
    pub read_only: bool,
    pub exec: Grant,
    pub net: Grant,
    pub env: Grant,
    pub plan: bool,
    pub json: bool,
    pub all: bool,
    pub fix: bool,
    /// Only says if the text is formatted.
    pub check: bool,
    /// The names of the tests to run. Empty is all of them.
    pub only: Vec<String>,
    /// Errors begin with the file: `a.tanda:3:14: C020 ...`
    pub file_names: bool,
    pub seconds: u64,
    /// None is no limit.
    pub steps: Option<u64>,
    /// What stands after `--`, for the program
    pub args: Vec<String>,
    /// Only for the server: agents may read what is open in the IDE.
    pub ide: bool,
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
            env: None,
            plan: false,
            json: false,
            all: false,
            fix: false,
            check: false,
            only: vec![],
            file_names: false,
            seconds: 60,
            steps: None,
            args: vec![],
            ide: false,
        }
    }
}

const COMMANDS: &[&str] = &["check", "test", "fmt", "plan", "undo", "guide", "builtins", "mcp", "lsp", "ide-server", "help"];
const OPTIONS: &[&str] = &[
    "--root",
    "--allow-read",
    "--allow-write",
    "--read-only",
    "--allow-exec",
    "--allow-net",
    "--allow-env",
    "--plan",
    "--json",
    "--all",
    "--fix",
    "--check",
    "--only",
    "--file-names",
    "--seconds",
    "--steps",
    "--ide",
    "--help",
    "--version",
];

pub const USAGE: &str = "\
tanda FILE             run a program (- reads it from stdin)
tanda -e 'CODE'        run this text
tanda FILE -- a b      run it with arguments: args() gives them, and stdin() what is piped in
tanda plan FILE        show what it would change, as diffs, and write nothing (also --plan)
tanda check FILE       only check it; --fix applies the repairs that the messages propose
tanda test FILE        run its tests; what they change in files is taken back; --only NAME runs one
tanda fmt FILE         put its spaces and indentation in order; --check only says if they are
tanda undo             take back the last run that wrote files
tanda guide            the language, for agents
tanda builtins [WORD]  the functions and methods
tanda mcp              serve the tools 'tanda' and 'tanda_undo' over stdio; --ide adds a look at what the IDE has open
tanda lsp              serve an editor over stdio (Language Server Protocol)

A program reads and writes inside the project folder and nothing else, unless you say so:
  --root DIR           the project folder (default: this one)
  --allow-read DIR     read there too        --allow-write DIR   write there too
  --read-only          write nothing
  --allow-exec[=a,b]   start programs        --allow-net[=hosts] use HTTP
  --allow-env[=names]  read environment variables
Other options:
  --json               the result as one JSON object
  --all                do not cut long results
  --file-names         errors begin with FILE:LINE:COLUMN, for editors
  --seconds N          time limit (default 60)
  --steps N            limit on calls, turns of loops and work on big data, the same on every computer
";

/// `Err` is one line for the user.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<(Command, Settings), String> {
    let mut args = args.into_iter();
    let mut set = Settings::default();
    let mut words: Vec<String> = vec![];
    let mut code: Option<String> = None;
    let mut open_grant: Option<String> = None;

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
            "--allow-read" => set.read.push(needs("a folder")?.into()),
            "--allow-write" => set.write.push(needs("a folder")?.into()),
            "--seconds" => {
                let text = needs("a number")?;
                set.seconds = text.parse().ok().filter(|n| *n > 0).ok_or(format!("--seconds needs a whole number from 1, not {text}"))?;
            }
            "--steps" => {
                let text = needs("a number")?;
                let steps = text.parse().ok().filter(|n| *n > 0).ok_or(format!("--steps needs a whole number from 1, not {text}"))?;
                set.steps = Some(steps);
            }
            "--only" => set.only.push(needs("the name of a test")?),
            "--allow-exec" | "--allow-net" | "--allow-env" => {
                let grant = match name.as_str() {
                    "--allow-exec" => &mut set.exec,
                    "--allow-net" => &mut set.net,
                    _ => &mut set.env,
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
            "--plan" => set.plan = true,
            "--json" => set.json = true,
            "--all" => set.all = true,
            "--fix" => set.fix = true,
            "--check" => set.check = true,
            "--file-names" => set.file_names = true,
            "--ide" => set.ide = true,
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
        _ => "run".into(),
    };
    let takes = match command.as_str() {
        "run" | "check" | "test" | "fmt" | "plan" | "builtins" => 1,
        _ => 0,
    };
    if words.len() > takes || (code.is_some() && !words.is_empty()) {
        let extra = words.last().map_or("", String::as_str);
        return Err(match open_grant {
            Some(grant) => format!("too many arguments: {extra}. To allow only some, write {grant}=NAME"),
            None if words.len() > takes && matches!(command.as_str(), "run" | "plan" | "test") => {
                format!("too many arguments: {extra}. What is for the program stands after --, and args() gives it")
            }
            None => format!("too many arguments: {extra}"),
        });
    }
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
        "test" => Command::Test(source()?),
        "fmt" => Command::Fmt(source()?),
        "builtins" => Command::Builtins(word),
        "undo" => Command::Undo,
        "guide" => Command::Guide,
        "mcp" => Command::Mcp,
        "lsp" => Command::Lsp,
        "ide-server" => Command::IdeServer,
        _ => Command::Help,
    };
    if code.is_some() {
        return Err("-e goes with running, check, test, fmt or plan".into());
    }
    if set.fix && !matches!(command, Command::Check(Source::File(_))) {
        return Err("--fix goes with: tanda check --fix FILE".into());
    }
    if set.check && !matches!(command, Command::Fmt(_)) {
        return Err("--check goes with: tanda fmt --check FILE".into());
    }
    if !set.only.is_empty() && !matches!(command, Command::Test(_)) {
        return Err("--only goes with: tanda test --only NAME FILE".into());
    }
    if set.plan && !matches!(command, Command::Run(_) | Command::Mcp) {
        return Err("--plan goes with running a program".into());
    }
    if !set.args.is_empty() && !matches!(command, Command::Run(_) | Command::Test(_)) {
        return Err("arguments after -- go with running or testing a program".into());
    }
    if command == Command::Mcp && (set.json || set.all) {
        return Err("--json and --all do not go with tanda mcp".into());
    }
    if set.ide && command != Command::Mcp {
        return Err("--ide goes with: tanda mcp --ide".into());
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
        assert_eq!(read(&["test", "-e", "1"]).unwrap().0, Command::Test(Source::Text("1".into())));
        assert_eq!(read(&["fmt", "a.tanda"]).unwrap().0, Command::Fmt(file("a.tanda")));
        assert_eq!(read(&["test", "--only", "a b", "--only=c", "a.tanda"]).unwrap().1.only, ["a b", "c"]);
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
    fn grants() {
        let set = |line: &[&str]| read(line).unwrap().1;
        assert_eq!(set(&["a"]).exec, None);
        assert_eq!(set(&["--allow-exec", "a"]).exec, Some(vec![]));
        assert_eq!(set(&["--allow-exec=git, cargo", "--allow-exec=npm", "a"]).exec, Some(vec!["git".into(), "cargo".into(), "npm".into()]));
        // Everything stays everything, in both orders
        assert_eq!(set(&["--allow-net", "--allow-net=x.org", "a"]).net, Some(vec![]));
        assert_eq!(set(&["--allow-net=x.org", "--allow-net", "a"]).net, Some(vec![]));
        assert_eq!(set(&["--allow-read", "x", "--allow-read=y", "a"]).read, [PathBuf::from("x"), "y".into()]);
        assert_eq!(set(&["--allow-env=HOME", "--seconds", "5", "a"]).seconds, 5);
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
            (&["--allow-exec=", "a"], "needs names"),
            (&["--jsno", "a"], "did you mean --json?"),
            (&["--json=1", "a"], "takes no value"),
            (&["--seconds", "0", "a"], "from 1"),
            (&["--seconds"], "needs a number"),
            (&["--steps", "0", "a"], "from 1"),
            (&["--steps=many", "a"], "not many"),
            (&["--root"], "needs a folder"),
            (&["-e"], "needs the text"),
            (&["-e", "1", "-e", "2"], "once"),
            (&["-e", "1", "a"], "too many"),
            (&["-e", "1", "undo"], "-e goes with"),
            (&["check"], "needs a FILE"),
            (&["check", "--fix", "-"], "--fix goes with"),
            (&["a", "--fix"], "--fix goes with"),
            (&["fmt"], "needs a FILE"),
            (&["a", "--check"], "--check goes with"),
            (&["check", "a", "--only", "x"], "--only goes with"),
            (&["test", "a", "--only"], "needs the name of a test"),
            (&["undo", "--plan"], "--plan goes with"),
            (&["mcp", "--all"], "do not go with tanda mcp"),
            (&["mcp", "x"], "too many"),
            (&["a", "--ide"], "--ide goes with"),
        ] {
            let message = read(line).unwrap_err();
            assert!(message.contains(part), "{line:?}: {message}");
        }
    }
}
