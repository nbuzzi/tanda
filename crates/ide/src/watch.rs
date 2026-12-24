//! Notices what others change in the open folder. What the IDE itself did is not told again.
//!
//! Windows and macOS watch a whole tree. Linux watches single folders, and only so many: those that Git does not ignore, and those that the
//! screen asked for. Where watching does not work at all, the folders that the screen asked for are looked at every two seconds.
use crate::disk::{Root, TEMP};
use crate::lock;
use crate::session::Events;
use crate::tree::{inner, walk, Place, Seen};
use notify::event::ModifyKind;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

/// Changes that come together are told together.
const QUIET: Duration = Duration::from_millis(50);
const LONGEST: Duration = Duration::from_millis(500);
/// More than this is told as "everything".
const MANY: usize = 1000;
const LOOK: Duration = Duration::from_secs(2);
/// Folders that are looked at when watching does not work
const LOOKED_AT: usize = 500;

type Stamp = Option<(SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    let meta = fs::symlink_metadata(path).ok()?;
    Some((meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), if meta.is_file() { meta.len() } else { 0 }))
}

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    /// It could not all be told: the queue was full, or the system lost something.
    lost: AtomicBool,
    /// What the IDE did, and how it was then
    own: Mutex<HashMap<PathBuf, Stamp>>,
    /// Folders that the screen asked for since the last look
    asked: Mutex<Vec<PathBuf>>,
}

pub struct Watch {
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Watch {
    pub fn new(root: Arc<Root>, events: Events) -> Watch {
        let shared = Arc::new(Shared::default());
        let ours = shared.clone();
        let thread = std::thread::Builder::new().name("watch".into()).spawn(move || run(&root, &events, &ours)).ok();
        Watch { shared, thread: Mutex::new(thread) }
    }

    /// The IDE did this itself.
    pub fn own(&self, path: &Path) {
        let mut own = lock(&self.shared.own);
        if own.len() > 10_000 {
            own.clear();
        }
        own.insert(path.into(), stamp(path));
    }

    /// The screen shows this folder.
    pub fn ask(&self, folder: PathBuf) {
        let mut asked = lock(&self.shared.asked);
        if asked.len() < LOOKED_AT && !asked.contains(&folder) {
            asked.push(folder);
        }
    }

    /// After it nothing is told any more.
    pub fn stop(&self) {
        self.shared.stop.store(true, SeqCst);
        if let Some(thread) = lock(&self.thread).take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Eyes<'a> {
    root: &'a Root,
    /// None: watching does not work here.
    watcher: Option<RecommendedWatcher>,
    /// Only on Linux
    watched: HashSet<PathBuf>,
    /// Without a watcher: what was in the folders
    seen: HashMap<PathBuf, BTreeMap<OsString, Stamp>>,
}

const WHOLE: bool = !cfg!(target_os = "linux");

fn run(root: &Root, events: &Events, shared: &Arc<Shared>) {
    let (send, receive) = sync_channel::<PathBuf>(20_000);
    let ours = shared.clone();
    let tell = move |event: notify::Result<Event>| match event {
        Ok(event) if event.need_rescan() => ours.lost.store(true, SeqCst),
        Ok(Event { kind: EventKind::Access(_), .. }) => {}
        Ok(event) => event.paths.into_iter().for_each(|path| {
            // A folder has other contents, or another time: what is in it says that better.
            let only_contents = matches!(event.kind, EventKind::Modify(kind) if !matches!(kind, ModifyKind::Name(_)));
            if only_contents && is_folder(&path) {
                return;
            }
            if send.try_send(path).is_err() {
                ours.lost.store(true, SeqCst);
            }
        }),
        Err(_) => ours.lost.store(true, SeqCst),
    };
    let watcher = notify::recommended_watcher(tell).ok();
    let mut eyes = Eyes { root, watcher, watched: HashSet::new(), seen: HashMap::new() };
    if WHOLE {
        let works = eyes.watcher.as_mut().is_some_and(|w| w.watch(&root.real, RecursiveMode::Recursive).is_ok());
        if !works {
            eyes.watcher = None;
        }
    } else {
        eyes.add(Place::top(root), false, &shared.stop, &mut BTreeSet::new());
    }
    eyes.watch(receive, events, shared);
}

impl Eyes<'_> {
    /// Watches this folder and those in it, and notes what is there already: it may have come before the watcher.
    fn add(&mut self, from: Place, only: bool, stop: &AtomicBool, there: &mut BTreeSet<PathBuf>) {
        let root = self.root;
        let mut works = true;
        let start = from.real.clone();
        walk(root, from, false, &mut |seen| {
            match seen {
                Seen::File(path) => drop(there.insert(path.into())),
                Seen::Folder(path) => {
                    there.insert(path.into());
                    if !self.watched.contains(path) {
                        match self.watcher.as_mut().map(|w| w.watch(path, RecursiveMode::NonRecursive)) {
                            Some(Ok(())) => drop(self.watched.insert(path.into())),
                            // Gone already, or not ours to read
                            Some(Err(_)) if path != start && fs::read_dir(path).is_err() => {}
                            _ => works = false,
                        }
                    }
                }
            }
            works && !only && !stop.load(SeqCst)
        });
        if !works {
            self.watcher = None;
            self.watched.clear();
        }
    }

    fn watch(&mut self, receive: Receiver<PathBuf>, events: &Events, shared: &Shared) {
        let mut paths = BTreeSet::new();
        let (mut first, mut last, mut looked) = (None, Instant::now(), Instant::now());
        while !shared.stop.load(SeqCst) {
            match receive.recv_timeout(QUIET) {
                Ok(path) => {
                    let hidden = path.components().any(|p| p.as_os_str().to_string_lossy().starts_with(TEMP));
                    if !hidden && !path.ancestors().take_while(|p| *p != self.root.real).any(|p| inner(self.root, p)) {
                        paths.insert(path);
                        last = Instant::now();
                        first.get_or_insert(last);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => std::thread::sleep(QUIET),
            }
            self.asked(shared);
            if self.watcher.is_none() && looked.elapsed() >= LOOK {
                paths.extend(self.look());
                looked = Instant::now();
                first.get_or_insert(looked);
            }
            let lost = shared.lost.swap(false, SeqCst);
            if lost {
                events.send("files.changed", json!({"paths": null}));
                paths.clear();
            }
            if first.is_some_and(|first| last.elapsed() >= QUIET || first.elapsed() >= LONGEST) {
                first = None;
                self.tell(std::mem::take(&mut paths), events, shared);
            }
        }
    }

    fn asked(&mut self, shared: &Shared) {
        for folder in std::mem::take(&mut *lock(&shared.asked)) {
            if self.watcher.is_none() {
                if self.seen.len() < LOOKED_AT {
                    self.seen.entry(folder.clone()).or_insert_with(|| contents(&folder));
                }
            } else if !WHOLE && !self.watched.contains(&folder) {
                // One that Git ignores: only this one, and not all that is below.
                self.add(Place::at(self.root, &folder), true, &shared.stop, &mut BTreeSet::new());
            }
        }
    }

    fn look(&mut self) -> Vec<PathBuf> {
        let mut out = vec![];
        for (folder, old) in &mut self.seen {
            let now = contents(folder);
            let names: BTreeSet<&OsString> = old.keys().chain(now.keys()).collect();
            out.extend(names.into_iter().filter(|n| old.get(*n) != now.get(*n)).map(|n| folder.join(n)));
            *old = now;
        }
        out
    }

    fn tell(&mut self, mut paths: BTreeSet<PathBuf>, events: &Events, shared: &Shared) {
        if !WHOLE && self.watcher.is_some() {
            // First what is gone: a folder with a new name is still the same one for the system.
            for path in paths.iter().filter(|p| !p.is_dir()) {
                let below: Vec<PathBuf> = self.watched.iter().filter(|w| w.starts_with(path)).cloned().collect();
                for old in below {
                    self.watched.remove(&old);
                    let _ = self.watcher.as_mut().map(|w| w.unwatch(&old));
                }
            }
            let new: Vec<PathBuf> = paths.iter().filter(|p| !self.watched.contains(*p) && is_folder(p)).cloned().collect();
            for path in new {
                let place = Place::at(self.root, path.parent().unwrap_or(&path));
                if !place.ignores(&path, true) {
                    self.add(place.below(path), false, &shared.stop, &mut paths);
                }
            }
        }
        // How Windows calls the old file for a moment while it is replaced
        let passing = |p: &Path| cfg!(windows) && p.to_str().is_some_and(|t| t.ends_with(".TMP") && t.contains("~RF")) && !p.exists();
        paths.retain(|p| !passing(p));
        {
            let mut own = lock(&shared.own);
            paths.retain(|path| match own.get(path) {
                Some(then) if *then == stamp(path) => false,
                Some(_) => {
                    own.remove(path);
                    true
                }
                None => true,
            });
        }
        let known: Vec<String> = paths.iter().filter_map(|p| self.root.shown(p)).filter(|p| !p.is_empty()).collect();
        if known.is_empty() || shared.stop.load(SeqCst) {
            return;
        }
        events.send("files.changed", if known.len() > MANY { json!({"paths": null}) } else { json!({"paths": known}) });
    }
}

fn is_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

fn contents(folder: &Path) -> BTreeMap<OsString, Stamp> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|e| (e.file_name(), stamp(&e.path()))).filter(|(name, _)| !name.to_string_lossy().starts_with(TEMP)).collect()
}
