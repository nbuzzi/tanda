//! `tanda --watch`: runs a program, and runs it again when one of its files is saved. What does not pass the checker stops nothing: the
//! message comes, and the program from before goes on. The pages of a server ask it for news and follow (`tanda_vm`, `web.rs`).
//!
//! It looks at the files again and again instead of waiting for the system to tell it, because that works everywhere: in containers, on
//! network drives and in WSL.
use crate::args::{Settings, Source};
use crate::output::{self, Cut};
use crate::run::{self, Job, Mode, Script};
use crate::{end, live, on_stop, show, source, write, Stop};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use tanda_core::sources::{Files, Found, Lost};
use tanda_core::{Sources, Watched};
use tanda_host::outlet::{self, Stream};
use tanda_host::Project;

const LOOK: Duration = Duration::from_millis(150);
/// An editor writes a file in several steps.
const CALM: Duration = Duration::from_millis(40);

/// The files of the program, with what was in them. None is one that is not there: it may come.
type Texts = BTreeMap<PathBuf, (Option<SystemTime>, Option<Vec<u8>>)>;

fn look(path: &Path) -> (Option<SystemTime>, Option<Vec<u8>>) {
    (std::fs::metadata(path).and_then(|m| m.modified()).ok(), std::fs::read(path).ok())
}

/// The files of the project, and which ones were asked for
struct Asked<'a> {
    files: Project,
    root: &'a Path,
    asked: &'a mut Vec<PathBuf>,
}

impl Files for Asked<'_> {
    fn main(&mut self) -> Result<String, String> {
        self.files.main()
    }
    fn find(&mut self, path: &str) -> Result<Found, Lost> {
        self.asked.push(self.root.join(path));
        self.files.find(path)
    }
}

/// The files that this program uses, and what is wrong with it.
fn check(script: &Script, set: &Settings) -> (Vec<PathBuf>, Option<String>) {
    let mut asked: Vec<PathBuf> = script.file.iter().cloned().collect();
    let wrong = run::guarded(|| {
        let mut sources = Sources::new(&*script.text);
        let mut files = Asked { files: Project::new(&set.root, script.file.as_deref()), root: &set.root, asked: &mut asked };
        let tree = tanda_syntax::load(&mut sources, &mut files);
        let end = tree.and_then(|tree| tanda_check::check_here(&tree, &sources).map(|_| ()));
        end.err().map(|diags| output::failed(&run::problems(diags, &sources)))
    });
    (asked, wrong.unwrap_or_else(|panic| Some(format!("error inside of tanda: {panic}"))))
}

/// The files that were sent to pages, by their address
type Sent = Arc<Mutex<BTreeMap<String, String>>>;

struct Running {
    job: Arc<Job>,
    watched: Arc<Watched>,
    thread: std::thread::JoinHandle<()>,
}

fn start(script: Script, set: &Settings, number: usize, sent: &Sent, current: &Mutex<Option<Arc<Job>>>) -> Running {
    // Another one also after `tanda` itself was started again.
    let began = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let watched = Arc::new(Watched { run: format!("{began:x}-{number}"), wrong: Mutex::default(), sent: sent.clone() });
    let job = Arc::new(Job::watched(watched.clone()));
    *current.lock().unwrap_or_else(|e| e.into_inner()) = Some(job.clone());
    let (ours, set) = (job.clone(), set.clone());
    let thread = std::thread::spawn(move || {
        let mode = Mode { live: Some(live), ..Mode::default() };
        let report = run::run(&script, &set, mode, &ours, |value| Ok(output::Shown::new(value)));
        if !ours.stopped() {
            let (text, error) = output::text(&report, false, if set.all { Cut::No } else { Cut::Command });
            show(&text);
            write(Stream::Err, &error);
            ours.shown();
        }
    });
    Running { job, watched, thread }
}

/// Goes on until somebody stops it.
pub fn watch(path: &Path, set: &Settings) -> Result<i32, Stop> {
    let current = Arc::new(Mutex::new(None::<Arc<Job>>));
    let ours = current.clone();
    on_stop(move || {
        // It ends, also when nobody reads what it has to say.
        outlet::begin();
        if let Some(job) = ours.lock().unwrap_or_else(|e| e.into_inner()).as_deref() {
            if let Err(error) = job.stop() {
                write(Stream::Err, &error.to_string());
            }
        }
        end(130);
    });
    let say = |line: &str| {
        let _ = write(Stream::Err, line);
    };
    // The first time there has to be a file.
    source(&Source::File(path.into()))?;
    let mut running: Option<Running> = None;
    let sent = Sent::default();
    let mut texts = Texts::new();
    let mut because = String::new();
    let mut number = 0;
    loop {
        number += 1;
        let script = source(&Source::File(path.into()));
        let (used, wrong) = match &script {
            Ok(script) => check(script, set),
            Err(stop) => (vec![path.into()], Some(stop.1.clone())),
        };
        // What it used before stays, because of a `use` with a mistake in it nothing is known about the others.
        if wrong.is_none() {
            texts.retain(|path, _| used.contains(path));
        }
        for file in used {
            texts.entry(file.clone()).or_insert_with(|| look(&file));
        }
        match (script, wrong) {
            (Ok(script), None) => {
                if let Some(old) = running.take() {
                    if let Err(error) = old.job.stop() {
                        say(&error.to_string());
                    }
                    let _ = old.thread.join();
                    say(&format!("{because}: started again"));
                } else if !because.is_empty() {
                    say(&format!("{because}: started"));
                }
                running = Some(start(script, set, number, &sent, &current));
            }
            (_, wrong) => {
                let wrong = wrong.unwrap_or_default();
                say(&wrong);
                if let Some(old) = &running {
                    say("the program from before goes on");
                    *old.watched.wrong.lock().unwrap_or_else(|e| e.into_inner()) = wrong;
                }
            }
        }
        because = wait(&mut texts, &set.root);
    }
}

/// Until the text of one of them is another one. Gives its name.
fn wait(texts: &mut Texts, root: &Path) -> String {
    loop {
        std::thread::sleep(LOOK);
        let touched =
            |(path, (time, _)): &(&PathBuf, &(Option<SystemTime>, _))| *time != std::fs::metadata(path).and_then(|m| m.modified()).ok();
        if !texts.iter().any(|entry| touched(&entry)) {
            continue;
        }
        std::thread::sleep(CALM);
        let mut changed = None;
        for (path, seen) in texts.iter_mut() {
            let now = look(path);
            if now.1 != seen.1 {
                changed.get_or_insert_with(|| path.strip_prefix(root).unwrap_or(path).display().to_string());
            }
            *seen = now;
        }
        if let Some(name) = changed {
            return name;
        }
    }
}
