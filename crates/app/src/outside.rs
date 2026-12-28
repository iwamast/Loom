//! Folders outside of the project. They are not catalogued: only folders that are open are read, each in a
//! thread of its own, since a sleeping disk or a dead network drive may take minutes to answer.
use crate::listing::Entries;
use clio_catalog::{Entry, ThumbState, entry_at, look, watch};
use futures::channel::mpsc::UnboundedSender;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// A search in sub-folders ends here: whole drives would not fit into memory.
pub const MOST: usize = 200_000;

pub enum News {
    Read { dir: String, ticket: u64, found: Result<Vec<Entry>, String>, watch: Option<Box<dyn Send>> },
    /// Files in this folder changed.
    Changed(String),
    /// Favourites and things on the shelf that lie on one drive.
    Seen { drive: String, found: Vec<(String, Seen)> },
    /// More from a search in sub-folders; none when it is over.
    Walked { dir: String, ticket: u64, found: Vec<Entry>, over: bool },
}

/// What is known of a single thing that the user keeps a link to.
#[derive(Clone, Debug, PartialEq)]
pub enum Seen {
    Here(Box<Entry>),
    Gone,
    /// Nothing can be told: the drive is not there, or does not let us look.
    Away,
}

/// Single things are looked for again after this long, while they are on screen.
const LOOK_AGAIN: Duration = Duration::from_secs(5);

struct Dir {
    ticket: u64,
    since: Instant,
    /// Has been read before, so that something can be shown while it is read again.
    seen: bool,
    error: Option<String>,
    _watch: Option<Box<dyn Send>>,
}

pub struct Walk {
    ticket: u64,
    cancel: Arc<AtomicBool>,
    pub entries: Entries,
    pub over: bool,
    pub stopped: bool,
}

/// How far a folder has been read.
pub enum State {
    Reading(Duration),
    Ready,
    Failed(String),
}

pub struct Outside {
    entries: Entries,
    dirs: HashMap<String, Dir>,
    walks: HashMap<String, Walk>,
    seen: HashMap<String, Seen>,
    /// When things on a drive were looked for, and whether that goes on still.
    asked: HashMap<String, (Option<Instant>, bool)>,
    /// Files that may only be online, but that the user asked to see.
    fetched: HashSet<String>,
    /// Hidden files are shown.
    pub hidden: bool,
    tickets: u64,
    tx: UnboundedSender<News>,
}

/// Google Drive shows a drive of its own, whose files do not tell whether they are here or only online.
pub fn mute(p: &Path) -> bool {
    use windows::Win32::Storage::FileSystem::GetVolumeInformationW;
    use windows::core::HSTRING;
    let Some(root) = p.ancestors().last() else { return false };
    let mut name = [0u16; 261];
    let ok = unsafe { GetVolumeInformationW(&HSTRING::from(root.as_os_str()), Some(&mut name), None, None, None, None) }.is_ok();
    let name = String::from_utf16_lossy(&name).to_lowercase();
    ok && name.contains("google") && (name.contains("drive") || name.contains("ドライブ"))
}

/// `D:`, or `//server/share`.
fn drive(rel: &str) -> &str {
    let end = if rel.starts_with("//") { rel.match_indices('/').nth(3).map(|x| x.0) } else { rel.find('/') };
    &rel[..end.unwrap_or(rel.len())]
}

/// Asks the folder about it, as a listing does: the thing itself is not opened, so nothing is downloaded.
fn see(path: &Path, rel: &str, online: bool) -> Seen {
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, FILETIME};
    use windows::Win32::Storage::FileSystem::{FindClose, FindFirstFileW, WIN32_FIND_DATAW};
    use windows::core::HSTRING;
    if path.parent().is_none() {
        // A whole drive, and we know that it is there.
        return Seen::Here(Box::new(entry_at(rel, 0x10, 0, (0, 0), false)));
    }
    let mut d = WIN32_FIND_DATAW::default();
    match unsafe { FindFirstFileW(&HSTRING::from(path.as_os_str()), &mut d) } {
        Ok(h) => {
            let _ = unsafe { FindClose(h) };
            let long = |a: u32, b: u32| (a as u64) << 32 | b as u64;
            let time = |t: FILETIME| (long(t.dwHighDateTime, t.dwLowDateTime) as i64 - 116_444_736_000_000_000).max(0);
            Seen::Here(Box::new(entry_at(rel, d.dwFileAttributes, long(d.nFileSizeHigh, d.nFileSizeLow), (time(d.ftLastWriteTime), time(d.ftCreationTime)), online)))
        }
        Err(e) if [ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND].iter().any(|c| c.to_hresult() == e.code()) => Seen::Gone,
        Err(_) => Seen::Away,
    }
}

/// All of these are on one drive. May take long.
pub fn see_all(v: Vec<(String, PathBuf)>) -> Vec<(String, Seen)> {
    let Some(root) = v.first().and_then(|x| x.1.ancestors().last()) else { return vec![] };
    let there = std::fs::metadata(root).is_ok();
    let online = there && mute(root);
    v.into_iter().map(|(rel, p)| {
        let s = if there { see(&p, &rel, online) } else { Seen::Away };
        (rel, s)
    }).collect()
}

fn parent(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(d, _)| d)
}

impl Outside {
    pub fn new(tx: UnboundedSender<News>) -> Self {
        Self { entries: Entries::new(), dirs: HashMap::new(), walks: HashMap::new(), seen: HashMap::new(), asked: HashMap::new(), fetched: HashSet::new(), hidden: false, tickets: 0, tx }
    }

    pub fn entries(&self) -> &Entries {
        &self.entries
    }

    pub fn get(&self, rel: &str) -> Option<&Entry> {
        self.entries.get(rel).or_else(|| self.walks.values().find_map(|w| w.entries.get(rel))).or_else(|| match self.seen.get(rel) {
            Some(Seen::Here(e)) => Some(e),
            _ => None,
        })
    }

    pub fn seen(&self, rel: &str) -> Option<&Seen> {
        self.seen.get(rel)
    }

    /// Looks for single things now and then, each drive in a thread of its own: one that sleeps holds up no other.
    pub fn look_for(&mut self, rels: Vec<String>, abs: impl Fn(&str) -> PathBuf) {
        let mut by: HashMap<String, Vec<String>> = HashMap::new();
        for r in rels {
            by.entry(drive(&r).into()).or_default().push(r);
        }
        for (drive, v) in by {
            let a = self.asked.entry(drive.clone()).or_default();
            if a.1 || a.0.is_some_and(|t| t.elapsed() < LOOK_AGAIN) && v.iter().all(|r| self.seen.contains_key(r)) {
                continue;
            }
            *a = (Some(Instant::now()), true);
            let v: Vec<_> = v.into_iter().map(|r| (abs(&r), r)).map(|(p, r)| (r, p)).collect();
            let tx = self.tx.clone();
            std::thread::spawn(move || drop(tx.unbounded_send(News::Seen { drive, found: see_all(v) })));
        }
    }

    /// Something may have changed: looks again the next time.
    pub fn look_again(&mut self) {
        self.asked.values_mut().for_each(|a| a.0 = None);
    }

    /// Tells whether that is news.
    pub fn take_seen(&mut self, found: Vec<(String, Seen)>) -> bool {
        let mut new = false;
        for (r, s) in found {
            let s = if let Seen::Here(e) = s { Seen::Here(Box::new(self.known(*e))) } else { s };
            if self.seen.get(&r) != Some(&s) {
                self.seen.insert(r, s);
                new = true;
            }
        }
        new
    }

    /// Another project: it has links of its own.
    pub fn forget_seen(&mut self) {
        self.seen.clear();
        self.look_again();
    }

    pub fn state(&self, dir: &str) -> State {
        match self.dirs.get(dir) {
            Some(Dir { error: Some(e), .. }) => State::Failed(e.clone()),
            Some(d) if !d.seen => State::Reading(d.since.elapsed()),
            Some(_) => State::Ready,
            None => State::Reading(Duration::ZERO),
        }
    }

    pub fn walk(&self, dir: &str) -> Option<&Walk> {
        self.walks.get(dir)
    }

    /// Reads what is wanted and not read yet, and forgets the rest. `abs` gives the real path.
    /// Tells whether anything was forgotten.
    pub fn tend(&mut self, dirs: &HashSet<String>, walks: &HashSet<String>, abs: impl Fn(&str) -> PathBuf) -> bool {
        let before = self.dirs.len();
        self.dirs.retain(|d, _| dirs.contains(d));
        let gone = self.dirs.len() != before;
        if gone {
            let known = &self.dirs;
            self.entries.retain(|r, _| known.contains_key(parent(r)));
        }
        self.walks.retain(|d, w| walks.contains(d) || {
            w.cancel.store(true, Ordering::Relaxed);
            false
        });
        for d in dirs {
            if !self.dirs.contains_key(d) {
                self.read(d, abs(d));
            }
        }
        for d in walks {
            if !self.walks.contains_key(d) {
                self.start_walk(d, abs(d));
            }
        }
        gone
    }

    fn ticket(&mut self) -> u64 {
        self.tickets += 1;
        self.tickets
    }

    pub fn read(&mut self, dir: &str, path: PathBuf) {
        let ticket = self.ticket();
        let (watched, seen) = self.dirs.get_mut(dir).map_or((None, false), |d| (d._watch.take(), d.seen));
        let new = watched.is_none();
        self.dirs.insert(dir.into(), Dir { ticket, since: Instant::now(), seen, error: None, _watch: watched });
        let (tx, dir, hidden) = (self.tx.clone(), dir.to_string(), self.hidden);
        std::thread::spawn(move || {
            // Watched before it is read, so that nothing can slip in between.
            let (t, d) = (tx.clone(), dir.clone());
            let watch = new.then(|| watch(&path, false, move |_| drop(t.unbounded_send(News::Changed(d.clone())))).ok()).flatten();
            let found = look(&path, &dir, mute(&path), hidden).map_err(|e| clio_files::win::why_io(&e));
            let _ = tx.unbounded_send(News::Read { dir, ticket, found, watch });
        });
    }

    pub fn has(&self, dir: &str) -> bool {
        self.dirs.contains_key(dir)
    }

    pub fn is_read(&self, dir: &str) -> bool {
        self.dirs.get(dir).is_some_and(|d| d.seen || d.error.is_some())
    }

    pub fn is_idle(&self) -> bool {
        self.dirs.is_empty() && self.walks.is_empty()
    }

    /// Reads folders again that failed, or whose drive does not tell about changes.
    pub fn retry(&mut self, abs: impl Fn(&str) -> PathBuf) {
        for d in self.dirs.iter().filter(|(_, d)| d.error.is_some() || d.seen && d._watch.is_none()).map(|x| x.0.clone()).collect::<Vec<_>>() {
            let p = abs(&d);
            self.read(&d, p);
        }
    }

    /// Reads all open folders again.
    pub fn refresh(&mut self, abs: impl Fn(&str) -> PathBuf) {
        for d in self.dirs.keys().cloned().collect::<Vec<_>>() {
            let p = abs(&d);
            self.read(&d, p);
        }
        for d in self.walks.keys().cloned().collect::<Vec<_>>() {
            self.stop(&d);
            let p = abs(&d);
            self.start_walk(&d, p);
        }
    }

    fn start_walk(&mut self, dir: &str, path: PathBuf) {
        let (ticket, cancel) = (self.ticket(), Arc::new(AtomicBool::new(false)));
        self.walks.insert(dir.into(), Walk { ticket, cancel: cancel.clone(), entries: Entries::new(), over: false, stopped: false });
        let (tx, dir, hidden) = (self.tx.clone(), dir.to_string(), self.hidden);
        std::thread::spawn(move || {
            let mute = mute(&path);
            let (mut stack, mut batch, mut n, mut last) = (vec![(path, dir.clone())], vec![], 0, Instant::now());
            while let Some((path, rel)) = stack.pop() {
                if cancel.load(Ordering::Relaxed) || n >= MOST {
                    break;
                }
                // What may not be read is left out.
                let v = look(&path, &rel, mute, hidden).unwrap_or_default();
                n += v.len();
                stack.extend(v.iter().filter(|e| e.kind == clio_catalog::Kind::Dir).map(|e| (path.join(e.name()), e.rel.clone())));
                batch.extend(v);
                // Sorting takes longer the more there is, so it is done less often then.
                if last.elapsed() > Duration::from_millis(150 + n as u64 / 100) {
                    last = Instant::now();
                    let found = std::mem::take(&mut batch);
                    if tx.unbounded_send(News::Walked { dir: dir.clone(), ticket, found, over: false }).is_err() {
                        return;
                    }
                }
            }
            let _ = tx.unbounded_send(News::Walked { dir, ticket, found: batch, over: true });
        });
    }

    /// Ends a search; what it has found stays.
    pub fn stop(&mut self, dir: &str) {
        if let Some(w) = self.walks.get_mut(dir).filter(|w| !w.over) {
            w.cancel.store(true, Ordering::Relaxed);
            w.stopped = true;
        }
    }

    fn known(&self, mut e: Entry) -> Entry {
        if e.online && self.fetched.contains(&e.rel) {
            e.online = false;
            e.thumb = if matches!(e.kind, clio_catalog::Kind::Image | clio_catalog::Kind::Mesh) { ThumbState::Pending } else { ThumbState::None };
        }
        // Pictures that are there stay on screen while a folder is read again.
        match self.get(&e.rel) {
            Some(o) if o.key == e.key && o.online == e.online => o.clone(),
            _ => e,
        }
    }

    /// Tells the folder whose contents are new.
    pub fn take(&mut self, n: News) -> Option<String> {
        match n {
            News::Read { dir, ticket, found, watch } => {
                self.dirs.get(&dir).filter(|d| d.ticket == ticket)?;
                let found = found.map(|v| v.into_iter().map(|e| self.known(e)).collect::<Vec<_>>());
                let d = self.dirs.get_mut(&dir)?;
                d.seen = found.is_ok();
                if watch.is_some() {
                    d._watch = watch;
                }
                self.entries.retain(|r, _| parent(r) != dir);
                match found {
                    Ok(v) => self.entries.extend(v.into_iter().map(|e| (e.rel.clone(), e))),
                    Err(e) => (d.error, d._watch) = (Some(e), None),
                }
                Some(dir)
            }
            News::Walked { dir, ticket, found, over } => {
                self.walks.get(&dir).filter(|w| w.ticket == ticket)?;
                let found: Vec<_> = found.into_iter().map(|e| self.known(e)).collect();
                let w = self.walks.get_mut(&dir)?;
                w.entries.extend(found.into_iter().map(|e| (e.rel.clone(), e)));
                w.over = over;
                Some(dir)
            }
            News::Seen { drive, found } => {
                if let Some(a) = self.asked.get_mut(&drive) {
                    a.1 = false;
                }
                self.take_seen(found);
                None
            }
            News::Changed(dir) => Some(dir),
        }
    }

    pub fn update(&mut self, e: Entry) {
        for m in std::iter::once(&mut self.entries).chain(self.walks.values_mut().map(|w| &mut w.entries)) {
            if let Some(o) = m.get_mut(&e.rel).filter(|o| o.key == e.key) {
                *o = e.clone();
            }
        }
        if let Some(Seen::Here(o)) = self.seen.get_mut(&e.rel).filter(|o| matches!(o, Seen::Here(o) if o.key == e.key)) {
            **o = e;
        }
    }

    /// The user wants to see a file even if it has to be downloaded.
    pub fn fetch(&mut self, rel: &str) {
        self.fetched.insert(rel.into());
        if let Some(e) = self.get(rel).cloned() {
            let e = self.known(e);
            self.update(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;
    use std::fs;

    #[test]
    fn reads_open_folders_only_and_walks_when_asked() {
        let d = tempfile::tempdir().unwrap();
        for f in ["a.png", "S/b.png", "S/T/c.fbx"] {
            fs::create_dir_all(d.path().join(f).parent().unwrap()).unwrap();
            fs::write(d.path().join(f), "x").unwrap();
        }
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        let mut o = Outside::new(tx);
        let root = d.path().to_path_buf();
        let abs = move |r: &str| root.join(r.trim_start_matches("X:").trim_start_matches('/'));
        let set = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<HashSet<_>>();
        let mut next = |o: &mut Outside| loop {
            let n = futures::executor::block_on(rx.next()).unwrap();
            if !matches!(n, News::Changed(_)) {
                break o.take(n);
            }
        };
        o.tend(&set(&["X:"]), &set(&[]), &abs);
        assert!(matches!(o.state("X:"), State::Reading(_)));
        assert_eq!(next(&mut o).unwrap(), "X:");
        assert!(matches!(o.state("X:"), State::Ready));
        assert_eq!(o.entries().keys().collect::<Vec<_>>(), ["X:/S", "X:/a.png"]);
        o.tend(&set(&["X:"]), &set(&["X:"]), &abs);
        while !o.walk("X:").unwrap().over {
            next(&mut o);
        }
        assert_eq!(o.walk("X:").unwrap().entries.len(), 5);
        assert!(o.get("X:/S/T/c.fbx").is_some());
        // Nothing of it is left once it is closed, and a folder that is not there says so.
        o.tend(&set(&["X:/gone"]), &set(&[]), &abs);
        next(&mut o);
        assert!(o.entries().is_empty() && o.walk("X:").is_none() && matches!(o.state("X:/gone"), State::Failed(_)));
    }

    #[test]
    fn single_things_as_in_a_list() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.png"), "xyz").unwrap();
        fs::create_dir(d.path().join("S")).unwrap();
        let v = look(d.path(), "X:/d", false, false).unwrap();
        let one = |n: &str| see_all(vec![(format!("X:/d/{n}"), d.path().join(n))]).remove(0).1;
        for e in v {
            let n = e.name().to_string();
            assert_eq!(one(&n), Seen::Here(Box::new(e)));
        }
        assert_eq!((one("b.png"), one("no/b.png")), (Seen::Gone, Seen::Gone));
        let free = (b'D'..=b'Z').rev().map(|c| format!("{}:", c as char)).find(|r| fs::metadata(format!("{r}\\")).is_err()).unwrap();
        assert_eq!(see_all(vec![(format!("{free}/a"), PathBuf::from(format!("{free}\\a")))]).remove(0).1, Seen::Away);
        assert!(matches!(&see_all(vec![("C:".into(), PathBuf::from("C:\\"))])[0].1, Seen::Here(e) if e.kind == clio_catalog::Kind::Dir && e.rel == "C:"));
        assert_eq!([drive("D:"), drive("D:/a/b"), drive("//s/x/a/b"), drive("//s/x")], ["D:", "D:", "//s/x", "//s/x"]);
        // Only online: known, and never read.
        let e = entry_at("X:/a.png", 0x40_0000, 3, (1, 1), false);
        assert!(e.online && e.thumb == ThumbState::None);
    }

    #[test]
    fn fetched_files_count_as_present() {
        let (tx, _rx) = futures::channel::mpsc::unbounded();
        let mut o = Outside::new(tx);
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.png"), "x").unwrap();
        for e in look(d.path(), "G:", true, false).unwrap() {
            o.entries.insert(e.rel.clone(), e);
        }
        assert!(o.get("G:/a.png").unwrap().online);
        o.fetch("G:/a.png");
        let e = o.get("G:/a.png").unwrap();
        assert!(!e.online && e.thumb == ThumbState::Pending);
        assert!(!mute(Path::new(r"C:\Windows")));
    }
}
