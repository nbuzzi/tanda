//! What the host promises, on real folders.
use super::*;
use std::collections::BTreeMap;
use std::fs;

mod changes;
#[cfg(all(target_arch = "x86_64", target_pointer_width = "64", any(windows, target_os = "linux")))]
mod libraries;
mod programs;
mod reading;
mod web;

/// A folder of its own, with a host that may do everything inside and has declared it.
struct Project {
    // First, so that it is dropped while its folder is there
    host: LocalHost,
    root: PathBuf,
    dir: tempfile::TempDir,
}

fn all_needs() -> Vec<Need> {
    [Effect::Read, Effect::Write, Effect::Exec, Effect::Net, Effect::Env, Effect::Lib].map(|effect| Need { effect, scope: vec![] }).to_vec()
}

fn need(effect: Effect, scope: &[&str]) -> Need {
    Need { effect, scope: scope.iter().map(|s| s.to_string()).collect() }
}

impl Project {
    fn new(files: &[(&str, &str)]) -> Project {
        Project::with(files, |_| {})
    }

    /// The project is in the folder `p` of the temporary one, so that there is an outside.
    fn with(files: &[(&str, &str)], change: impl FnOnce(&mut Options)) -> Project {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap().join("p");
        fs::create_dir(&root).unwrap();
        for (path, text) in files {
            put(&root.join(path), text.as_bytes());
        }
        let host = open(&root, change);
        Project { dir, root, host }
    }

    /// A new run in the same folder.
    fn again(&mut self, change: impl FnOnce(&mut Options)) {
        self.host = open(&self.root, change);
    }

    fn call(&self, name: &str, args: &[&str]) -> Result<Value, Error> {
        self.host.call(name, &args.iter().map(Value::str).collect::<Vec<_>>(), &[])
    }
    #[track_caller]
    fn ok(&self, name: &str, args: &[&str]) -> Value {
        self.call(name, args).unwrap_or_else(|e| panic!("{name} {args:?}: {e}"))
    }
    #[track_caller]
    fn fails(&self, code: &str, part: &str, name: &str, args: &[&str]) {
        let e = self.call(name, args).err().unwrap_or_else(|| panic!("{name} {args:?} should fail"));
        assert!(e.code == code && e.msg.contains(part), "{name} {args:?}: {e}");
    }
    fn run(&self, name: &str, program: &str, args: &[&str]) -> Result<Value, Error> {
        self.host.call(name, &[Value::str(program), Value::list(args.iter().map(Value::str).collect())], &[])
    }
    #[track_caller]
    fn text(&self, path: &str) -> String {
        string(&self.ok("read", &[path]))
    }
    fn paths(&self, glob: &str) -> Vec<String> {
        let Value::List(items) = self.ok("files", &[glob]) else { panic!() };
        items.iter().map(|f| string(field(f, "path"))).collect()
    }
    fn disk(&self, path: &str) -> String {
        String::from_utf8(fs::read(self.root.join(path)).unwrap()).unwrap()
    }
    /// A link to a folder that needs no administrator
    #[cfg(windows)]
    #[track_caller]
    fn junction(&self, name: &str, to: &Path) {
        // It takes what comes after a `/` for an option.
        let own = |path: &Path| path.to_str().unwrap().replace('/', "\\");
        let done =
            std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(own(&self.root.join(name))).arg(own(to)).output().unwrap();
        assert!(done.status.success(), "{done:?}");
    }
    fn there(&self, path: &str) -> bool {
        fs::symlink_metadata(self.root.join(path)).is_ok()
    }
    /// Commits, and gives kind, path, and lines added and removed.
    #[track_caller]
    fn commit(&self) -> Vec<String> {
        show(&self.host.commit().unwrap())
    }
    #[track_caller]
    fn undo(&self) -> Vec<String> {
        show(&undo(&self.root, &|| Ok(())).unwrap().changes)
    }
    fn tree(&self) -> BTreeMap<String, String> {
        snapshot(&self.root)
    }
}

/// Waits for a state, and fails only when it never comes.
fn until(what: &str, mut there: impl FnMut() -> bool) {
    let start = std::time::Instant::now();
    while !there() {
        assert!(start.elapsed() < std::time::Duration::from_secs(60), "never: {what}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn open(root: &Path, change: impl FnOnce(&mut Options)) -> LocalHost {
    let mut options =
        Options { root: root.into(), exec: Allow::All, net: Allow::All, env: Allow::All, lib: Allow::All, ..Default::default() };
    change(&mut options);
    let host = LocalHost::new(options).unwrap();
    host.declare(&all_needs()).unwrap();
    host
}

fn put(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
    // All have the same time, as after unpacking an archive: length and time say nothing about the contents.
    let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
    fs::File::options().write(true).open(path).unwrap().set_modified(time).unwrap();
}

fn show(changes: &[Change]) -> Vec<String> {
    changes.iter().map(|c| format!("{} {} +{} -{}", c.kind, c.path, c.added, c.removed)).collect()
}

fn string(value: &Value) -> String {
    let Value::Str(text) = value else { panic!("{value:?}") };
    text.to_string()
}

fn field<'a>(value: &'a Value, name: &str) -> &'a Value {
    let Value::Record(record) = value else { panic!("{value:?}") };
    &record.fields[record.names.iter().position(|n| **n == *name).unwrap()]
}

/// Every file, folder and link, with contents and rights. Without our own notes.
fn snapshot(root: &Path) -> BTreeMap<String, String> {
    fn add(root: &Path, folder: &Path, out: &mut BTreeMap<String, String>) {
        for item in fs::read_dir(folder).unwrap() {
            let path = item.unwrap().path();
            let name = paths::shown(root, &path);
            let meta = fs::symlink_metadata(&path).unwrap();
            #[cfg(unix)]
            let mode = std::os::unix::fs::PermissionsExt::mode(&meta.permissions());
            #[cfg(not(unix))]
            let mode = 0;
            if name == ".tanda" {
                continue;
            } else if meta.is_symlink() {
                out.insert(name, format!("-> {:?}", fs::read_link(&path).unwrap()));
            } else if meta.is_dir() {
                out.insert(name, "folder".into());
                add(root, &path, out);
            } else {
                out.insert(name, format!("{mode:o} {:?}", String::from_utf8_lossy(&fs::read(&path).unwrap())));
            }
        }
    }
    let mut out = BTreeMap::new();
    add(root, root, &mut out);
    out
}

#[test]
fn every_builtin_of_the_host_is_here() {
    let p = Project::new(&[]);
    assert_eq!(p.ok("args", &[]), Value::list(vec![]));
    p.fails("R010", "no standard input", "stdin", &[]);
    let clock = || if let Value::Float(t) = p.ok("clock", &[]) { t } else { panic!() };
    let first = clock();
    std::thread::sleep(std::time::Duration::from_millis(20));
    // Not how much more: that depends on what else the computer does.
    assert!(first >= 0.0 && clock() - first >= 0.02);
    let takes = |b: &&tanda_core::builtins::Builtin| b.run == tanda_core::builtins::Run::Host && !b.sig.starts_with("()");
    for b in tanda_core::builtins::ALL.iter().filter(takes) {
        let e = p.host.call(b.name, &[], &[]).unwrap_err();
        assert_eq!(e, wrong(), "{}", b.name);
    }
    assert!(p.call("map", &[]).is_err());
}

/// What the disk has behind a link that the run has removed is not in the folder that takes its place.
#[cfg(unix)]
#[test]
fn a_removed_link_leads_nowhere() {
    let p = Project::new(&[("notes", "n")]);
    let outside = p.dir.path().join("out");
    put(&outside.join("deep/theirs"), b"theirs");
    std::os::unix::fs::symlink("deep", outside.join("inner")).unwrap();
    std::os::unix::fs::symlink(&outside, p.root.join("way")).unwrap();
    p.ok("remove", &["way"]);
    p.ok("write", &["way/inner/theirs", "ours"]);
    assert_eq!(p.text("way/inner/theirs"), "ours");
    p.commit();
    assert_eq!((p.disk("way/inner/theirs"), fs::read(outside.join("deep/theirs")).unwrap()), ("ours".into(), b"theirs".to_vec()));
}
