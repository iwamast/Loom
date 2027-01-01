//! Background thread that owns the catalog, the folder watcher and the thumbnail worker process.
use anyhow::Result;
use loom_catalog::{Catalog, Delta, Dress, Ends, Entry, Kind, Meta, Project, ThumbState, outside, watch};
use loom_thumbnailer::looks::{Cut, Cuts, Looks};
use loom_thumbnailer::{Client, Event as Worker, Reply, Request, Tell};
use futures::channel::mpsc::UnboundedSender;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// Requests handed to the worker at a time. Kept small so newly visible files jump the queue.
const IN_FLIGHT: usize = 8;
/// Collect bursts of file events, but never hold a change longer than `BURST_MAX`.
const BURST_QUIET: Duration = Duration::from_millis(60);
const BURST_MAX: Duration = Duration::from_millis(250);
const WORKER_IDLE: Duration = Duration::from_secs(20);
const RECONNECT: Duration = Duration::from_secs(5);
const BUSY_RETRIES: u32 = 20;
/// Pictures of files outside of the project are made again after this long.
const OUTSIDE_AGE: Duration = Duration::from_secs(60 * 86_400);

pub enum Event {
    /// Catalog from the last session, before looking at the disk.
    Loaded(Vec<Entry>),
    Changed(Delta),
    Thumb(Entry),
    /// Thumbnails still to make.
    Pending(usize),
    /// Whether the catalog matches the disk as far as known.
    Indexed(bool),
    /// `None` clears the message.
    Error(Option<String>),
    /// The folder of the project cannot be read. Said again as long as that is so.
    Gone,
}

enum Msg {
    Files(Option<Vec<PathBuf>>),
    Worker(u32, Worker),
    Visible(Vec<String>, Vec<Entry>),
    ThumbLost(String, u64),
    /// Names and folders to leave out, and whether hidden files are wanted.
    Exclude(Vec<String>, Option<String>, bool),
    Rebuild,
    /// Compares everything with the disk once more.
    Look,
    /// Makes all pictures again.
    Pictures,
    Looks(Looks),
    /// What the ends of the names of textures mean.
    Ends(Ends),
    /// Whether models have their materials on.
    Dress(bool),
    Quit,
}

pub struct Engine {
    tx: Sender<Msg>,
}

impl Engine {
    pub fn start(project: Project, dress: bool, out: UnboundedSender<Event>) -> Self {
        let (tx, rx) = channel();
        let t = tx.clone();
        std::thread::Builder::new()
            .name("engine".into())
            .spawn(move || {
                let err = out.clone();
                let run = State::new(project, dress, out, t).and_then(|mut s| s.run(rx));
                if let Err(e) = run {
                    let _ = err.unbounded_send(Event::Error(Some(format!("カタログを開けません: {e:#}"))));
                }
            })
            .expect("spawn engine thread");
        Self { tx }
    }

    /// Files on screen, in order; their thumbnails are made first.
    /// `outside`: those that are not in the catalog and still need one.
    pub fn set_visible(&self, rels: Vec<String>, outside: Vec<Entry>) {
        let _ = self.tx.send(Msg::Visible(rels, outside));
    }

    /// The cached image file is gone or unreadable.
    pub fn thumb_lost(&self, rel: String, key: u64) {
        let _ = self.tx.send(Msg::ThumbLost(rel, key));
    }

    pub fn exclude(&self, p: &Project) {
        let _ = self.tx.send(Msg::Exclude(p.exclude.clone(), p.exclude_file.clone(), p.hidden));
    }

    /// Reads the whole project anew.
    pub fn rebuild(&self) {
        let _ = self.tx.send(Msg::Rebuild);
    }

    pub fn look_again(&self) {
        let _ = self.tx.send(Msg::Look);
    }

    pub fn remake_pictures(&self) {
        let _ = self.tx.send(Msg::Pictures);
    }

    /// What Unreal Engine has on materials. Pictures that would not be the same any more are made again.
    pub fn looks(&self, l: Looks) {
        let _ = self.tx.send(Msg::Looks(l));
    }

    pub fn ends(&self, e: Ends) {
        let _ = self.tx.send(Msg::Ends(e));
    }

    pub fn dress(&self, on: bool) {
        let _ = self.tx.send(Msg::Dress(on));
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Quit);
    }
}

struct State {
    project: Project,
    cat: Catalog,
    out: UnboundedSender<Event>,
    tx: Sender<Msg>,
    _watch: Option<Box<dyn Send>>,
    changed: Vec<PathBuf>,
    burst: Option<(Instant, Instant)>,
    resync_at: Option<Instant>,
    offline: bool,
    /// Windows sends no event when the root itself is moved or unplugged, so look now and then.
    root_check: Instant,
    // thumbnails
    pending: BTreeSet<String>,
    visible: Vec<String>,
    /// Files outside of the project that were on screen.
    outside: HashMap<String, Entry>,
    worker: Option<Client>,
    worker_gen: u32,
    next_id: u64,
    /// With whether an alpha channel is taken for what can be seen.
    in_flight: HashMap<u64, (String, u64, bool)>,
    retry: Vec<(Instant, String)>,
    tries: HashMap<u64, u32>,
    /// Were being processed when the worker died; run one by one to find the culprit.
    suspects: Vec<String>,
    idle_since: Option<Instant>,
    reported: usize,
    dress: bool,
    /// `None` until it is known whether there are any.
    looks: Option<Looks>,
    ends: Ends,
    /// What cuts holes into the pictures of the project. `None` after something has changed.
    cuts: Option<Cuts>,
    /// Whether the worker knows the pictures of the project, the looks, and the cuts.
    told: [bool; 3],
}

/// The name of a file without its ending.
fn stem(rel: &str) -> String {
    loom_media::stem(Path::new(rel))
}

fn model(e: &Entry) -> bool {
    e.kind == Kind::Mesh && e.thumb == ThumbState::Ready
}

impl State {
    fn new(project: Project, dress: bool, out: UnboundedSender<Event>, tx: Sender<Msg>) -> Result<Self> {
        let cat = Catalog::open(&project)?;
        let ends = project.shared.texture_ends.clone().map_or_else(Ends::default, Ends::new);
        Ok(Self {
            project, cat, out, tx, _watch: None, changed: vec![], burst: None, resync_at: None, offline: false, root_check: Instant::now(),
            pending: BTreeSet::new(), visible: vec![], outside: HashMap::new(), worker: None, worker_gen: 0, next_id: 0,
            in_flight: HashMap::new(), retry: vec![], tries: HashMap::new(), suspects: vec![],
            idle_since: None, reported: 0, dress, looks: None, ends, cuts: None, told: [false; 3],
        })
    }

    fn send(&self, e: Event) {
        let _ = self.out.unbounded_send(e);
    }

    fn run(&mut self, rx: Receiver<Msg>) -> Result<()> {
        self.send(Event::Loaded(self.cat.entries().values().cloned().collect()));
        self.pending = self.waiting();
        self.mend(|_| false);
        self.sync_all();
        if !self.offline {
            self.clean_cache();
        }
        loop {
            self.feed_worker();
            let now = Instant::now();
            let timers = [
                self.burst.map(|(first, last)| (last + BURST_QUIET).min(first + BURST_MAX)),
                self.resync_at,
                self.retry.iter().map(|r| r.0).min(),
                self.idle_since.map(|t| t + WORKER_IDLE),
                Some(self.root_check + RECONNECT),
            ];
            let wait = timers.iter().flatten().min().map_or(Duration::from_secs(3600), |t| t.saturating_duration_since(now));
            match rx.recv_timeout(wait) {
                Ok(m) => {
                    if !self.handle(m) {
                        return Ok(());
                    }
                    // Drain what is already queued before doing slower work.
                    while let Ok(m) = rx.try_recv() {
                        if !self.handle(m) {
                            return Ok(());
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
            self.timers();
        }
    }

    fn handle(&mut self, m: Msg) -> bool {
        match m {
            Msg::Quit => return false,
            Msg::Files(p) => {
                let now = Instant::now();
                match p {
                    Some(p) => {
                        self.changed.extend(p);
                        self.burst = Some((self.burst.map_or(now, |b| b.0), now));
                    }
                    None => self.resync_at = Some(now),
                }
            }
            Msg::Visible(v, more) => {
                self.visible = v;
                // Not worth reading what is no longer looked at.
                self.pending.retain(|r| !outside(r));
                for e in more {
                    self.want_outside(e);
                }
            }
            Msg::ThumbLost(rel, key) if outside(&rel) => {
                if let Some(e) = self.outside.get(&rel).filter(|e| e.key == key).cloned() {
                    let _ = std::fs::remove_file(self.project.outside_thumb(key).with_extension("json"));
                    self.want_outside(Entry { thumb: ThumbState::Pending, ..e });
                }
            }
            Msg::ThumbLost(rel, key) => {
                if let Ok(Some(_)) = self.cat.set_thumb(&rel, key, ThumbState::Pending, None) {
                    self.pending.insert(rel);
                }
            }
            Msg::Exclude(names, file, hidden) => {
                self.send(Event::Indexed(false));
                (self.project.exclude, self.project.exclude_file, self.project.hidden) = (names, file, hidden);
                self.cat.set_skip(&self.project);
                self.resync_at = Some(Instant::now());
            }
            Msg::Rebuild => {
                self.send(Event::Indexed(false));
                (self.burst, self.resync_at) = (None, None);
                self.changed.clear();
                let r = self.cat.rebuild();
                self.synced(r);
            }
            Msg::Look => {
                self.send(Event::Indexed(false));
                self.resync_at = Some(Instant::now());
            }
            Msg::Pictures => match self.cat.forget_thumbs(|_| true) {
                Ok(v) => {
                    for e in v {
                        // Ours alone, and made again right away.
                        let _ = std::fs::remove_file(self.project.thumb_path(e.key));
                        self.pending.insert(e.rel.clone());
                        self.send(Event::Thumb(e));
                    }
                }
                Err(e) => self.send(Event::Error(Some(format!("カタログに書き込めません: {e:#}")))),
            },
            Msg::Looks(l) => {
                if self.looks.as_ref() != Some(&l) {
                    (self.looks, self.told[1]) = (Some(l), false);
                    self.mend(|_| false);
                }
            }
            Msg::Ends(e) => {
                if self.ends.rows != e.rows {
                    self.ends = e;
                    self.recut();
                    self.mend(|_| false);
                }
            }
            Msg::Dress(on) => {
                self.dress = on;
                self.mend(|_| false);
            }
            Msg::Worker(g, Worker::Reply(r)) if g == self.worker_gen => self.reply(r),
            Msg::Worker(g, Worker::Exited) if g == self.worker_gen => self.worker_died(),
            Msg::Worker(..) => {}
        }
        true
    }

    fn timers(&mut self) {
        let now = Instant::now();
        if self.root_check + RECONNECT <= now {
            self.root_check = now;
            if !self.offline && !self.project.root.is_dir() {
                self.resync_at = Some(now);
            }
            // It may lie where nobody tells about changes.
            self.look_at_list();
        }
        if self.burst.is_some_and(|(first, last)| (last + BURST_QUIET).min(first + BURST_MAX) <= now) {
            self.look_at_list();
        }
        if self.resync_at.is_some_and(|t| t <= now) {
            self.resync_at = None;
            self.burst = None;
            self.changed.clear();
            self.sync_all();
        } else if self.burst.is_some_and(|(first, last)| (last + BURST_QUIET).min(first + BURST_MAX) <= now) {
            self.burst = None;
            let paths = std::mem::take(&mut self.changed);
            let r = self.cat.sync_paths(&paths);
            self.synced(r);
        }
        let (due, later): (Vec<_>, Vec<_>) = self.retry.drain(..).partition(|r| r.0 <= now);
        self.retry = later;
        self.pending.extend(due.into_iter().map(|r| r.1));
        if self.idle_since.is_some_and(|t| t + WORKER_IDLE <= now) {
            self.idle_since = None;
            self.stop_worker(); // gives its memory back
        }
    }

    /// The text file with what is left out was written: everything is looked at again.
    fn look_at_list(&mut self) {
        if self.cat.skip_changed() {
            self.send(Event::Indexed(false));
            self.cat.set_skip(&self.project);
            self.resync_at = Some(Instant::now());
        }
    }

    fn sync_all(&mut self) {
        if self._watch.is_none() {
            // Watch before scanning, so nothing can slip in between.
            let tx = self.tx.clone();
            self._watch = watch(&self.project.root, true, move |p| drop(tx.send(Msg::Files(p)))).ok();
        }
        let r = self.cat.sync_all();
        self.synced(r);
    }

    fn synced(&mut self, r: Result<Delta>) {
        match r {
            Ok(d) => {
                if std::mem::take(&mut self.offline) {
                    self.send(Event::Error(None));
                }
                if self._watch.is_none() {
                    self.resync_at = Some(Instant::now() + RECONNECT);
                }
                for r in &d.removed {
                    self.pending.remove(r);
                }
                for e in &d.upserted {
                    if e.thumb == ThumbState::Pending {
                        self.pending.insert(e.rel.clone());
                    }
                }
                let names: HashSet<String> = d.removed.iter().map(String::as_str).chain(d.upserted.iter().map(|e| e.rel.as_str())).filter(|r| Kind::of(r) == Kind::Image)
                    .map(|r| r.rsplit('/').next().unwrap_or(r).to_lowercase()).collect();
                if !d.is_empty() {
                    self.send(Event::Changed(d));
                }
                if !names.is_empty() {
                    self.told[0] = false;
                    self.recut();
                    self.mend(|w| w.pictures.iter().any(|p| names.contains(p)));
                }
                self.send(Event::Indexed(true));
            }
            Err(e) => {
                // Drive or network gone: keep showing the cached catalog and try again.
                self.offline = true;
                self.send(Event::Indexed(false));
                self._watch = None;
                self.resync_at = Some(Instant::now() + RECONNECT);
                self.send(Event::Error(Some(format!("プロジェクトのフォルダを読めません: {e:#}"))));
                self.send(Event::Gone);
            }
        }
    }

    /// Whether a picture of a model shows something else than it should.
    fn odd(&self, e: &Entry) -> bool {
        if e.kind == Kind::Image {
            // Without an alpha channel it is all the same.
            return e.thumb == ThumbState::Ready && matches!(e.meta.channels, Some(2 | 4)) && !e.meta.float && e.meta.cut != Some(self.ends.see_through(e.name()));
        }
        if !model(e) {
            return false;
        }
        match (&e.meta.dress, self.dress, &self.looks) {
            (d, false, _) => d.is_some(),
            (None, true, _) => true,
            (Some(d), true, _) if !self.cut_right(d) => true,
            (Some(d), true, Some(l)) => l.sign(&stem(&e.rel), &d.materials) != d.sign,
            (Some(_), true, None) => false,
        }
    }

    fn cut_right(&self, d: &Dress) -> bool {
        d.bases.as_ref().is_some_and(|b| self.cuts.as_ref().is_none_or(|c| c.sign(b) == d.cuts))
    }

    fn recut(&mut self) {
        (self.cuts, self.told[2]) = (None, false);
    }

    fn cuts(&mut self) -> &Cuts {
        let (ends, cat) = (&self.ends, &self.cat);
        self.cuts.get_or_insert_with(|| {
            let all: Vec<&Entry> = cat.entries().values().filter(|e| e.kind == Kind::Image).collect();
            Cuts::new(ends.cuts(&all).into_iter().map(|(n, by, inverted)| (all[n].rel.clone(), Cut { rel: all[by.at].rel.clone(), channel: by.channel as u8, inverted })))
        })
    }

    /// Has the pictures made again that are not right any more, or that `also` is true for.
    fn mend(&mut self, also: impl Fn(&Dress) -> bool) {
        self.cuts();
        let odd: HashSet<String> = self.cat.entries().values().chain(self.outside.values()).filter(|e| self.odd(e) || model(e) && self.dress && e.meta.dress.as_ref().is_some_and(|d| also(d))).map(|e| e.rel.clone()).collect();
        if odd.is_empty() {
            return;
        }
        crate::log(|| format!("{} files look different", odd.len()));
        match self.cat.forget_thumbs(|e| odd.contains(&e.rel)) {
            Ok(v) => for e in v {
                self.pending.insert(e.rel.clone());
                self.send(Event::Thumb(e));
            },
            Err(e) => self.send(Event::Error(Some(format!("カタログに書き込めません: {e:#}")))),
        }
        for rel in odd.into_iter().filter(|r| outside(r)) {
            if let Some(e) = self.outside.get_mut(&rel) {
                e.thumb = ThumbState::Pending;
                let e = e.clone();
                self.pending.insert(rel);
                self.send(Event::Thumb(e));
            }
        }
    }

    fn waiting(&self) -> BTreeSet<String> {
        self.cat.entries().values().filter(|e| e.thumb == ThumbState::Pending).map(|e| e.rel.clone()).collect()
    }

    /// Deletes cached images that no entry refers to any more (only inside our own cache folder).
    fn clean_cache(&self) {
        let list = |dir: &str| -> Vec<PathBuf> {
            let dirs = std::fs::read_dir(self.project.cache_dir.join(dir)).into_iter().flatten().flatten();
            dirs.flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten().map(|f| f.path())).collect()
        };
        // List first, then collect keys: a thumbnail made after the listing is never touched.
        let files = list("thumbs");
        let used: HashSet<PathBuf> = self.cat.entries().values().map(|e| self.project.thumb_path(e.key)).collect();
        let old = |f: &PathBuf| std::fs::metadata(f).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a > OUTSIDE_AGE));
        for f in files.into_iter().filter(|f| !used.contains(f)).chain(list("outside").into_iter().filter(old)) {
            let _ = std::fs::remove_file(f);
        }
    }

    // ---- thumbnails ----

    fn entry(&self, rel: &str) -> Option<&Entry> {
        if outside(rel) { self.outside.get(rel) } else { self.cat.entries().get(rel) }
    }

    /// Outside of the project there is no catalog: what was found out lies beside the picture.
    fn want_outside(&mut self, e: Entry) {
        let note = std::fs::read(self.project.outside_thumb(e.key).with_extension("json")).ok();
        if let Some(meta) = note.and_then(|b| serde_json::from_slice::<Meta>(&b).ok()) {
            let thumb = if meta.error.is_some() { ThumbState::Failed } else { ThumbState::Ready };
            let was = Entry { thumb, meta, ..e.clone() };
            if !self.odd(&was) {
                self.outside.insert(was.rel.clone(), was.clone());
                return self.send(Event::Thumb(was));
            }
        }
        self.pending.insert(e.rel.clone());
        self.outside.insert(e.rel.clone(), e);
    }

    fn next_job(&mut self) -> Option<String> {
        if !self.suspects.is_empty() {
            return if self.in_flight.is_empty() { self.suspects.pop() } else { None };
        }
        if let Some(i) = self.visible.iter().position(|r| self.pending.contains(r)) {
            let r = self.visible[i].clone();
            self.pending.remove(&r);
            return Some(r);
        }
        self.pending.pop_first()
    }

    fn feed_worker(&mut self) {
        while self.in_flight.len() < IN_FLIGHT && !self.offline {
            let Some(rel) = self.next_job() else { break };
            let Some(e) = self.entry(&rel).filter(|e| e.thumb == ThumbState::Pending) else { continue };
            let (key, out) = (e.key, self.project.thumb_of(e));
            if self.in_flight.values().any(|(_, k, _)| *k == key) {
                continue;
            }
            let (dress, cut) = (self.dress && e.kind == Kind::Mesh, match e.kind {
                Kind::Image => self.ends.see_through(e.name()),
                // What is transparent there never is anything else.
                k => k == Kind::Other,
            });
            self.next_id += 1;
            let req = Request { id: self.next_id, path: self.project.abs(&rel), out, dress, cut };
            let sent = self.tell(dress).and_then(|w| w.send(&Tell::Make(req)));
            if let Err(e) = sent {
                self.send(Event::Error(Some(format!("サムネイル生成プロセスを起動できません: {e:#}"))));
                self.stop_worker();
                self.pending.insert(rel);
                self.retry.push((Instant::now() + RECONNECT, String::new())); // wakes the loop
                break;
            }
            self.in_flight.insert(self.next_id, (rel, key, cut));
        }
        let busy = !self.in_flight.is_empty();
        if busy {
            self.idle_since = None;
        } else if self.worker.is_some() && self.idle_since.is_none() {
            self.idle_since = Some(Instant::now());
        }
        let n = self.pending.len() + self.in_flight.len() + self.suspects.len();
        if n != self.reported {
            self.reported = n;
            self.send(Event::Pending(n));
        }
    }

    fn worker(&mut self) -> Result<&mut Client> {
        if self.worker.is_none() {
            let exe = std::env::current_exe()?.with_file_name("loom-thumbnailer.exe");
            self.worker_gen += 1;
            let (tx, g) = (self.tx.clone(), self.worker_gen);
            let c = Client::spawn(&exe, move |e| drop(tx.send(Msg::Worker(g, e))))?;
            crate::log(|| format!("worker started pid={}", c.id()));
            (self.worker, self.told) = (Some(c), [false; 3]);
        }
        Ok(self.worker.as_mut().unwrap())
    }

    /// The worker, knowing what it needs for models with their materials.
    fn tell(&mut self, dress: bool) -> Result<&mut Client> {
        self.worker()?;
        if dress && !self.told[0] {
            let all = self.cat.entries().values().filter(|e| e.kind == Kind::Image).map(|e| e.rel.clone()).collect();
            let t = Tell::Images(self.project.root.clone(), all);
            self.worker()?.send(&t)?;
            self.told[0] = true;
        }
        if dress && !self.told[1] {
            let t = Tell::Looks(self.looks.clone().unwrap_or_default());
            self.worker()?.send(&t)?;
            self.told[1] = true;
        }
        if dress && !self.told[2] {
            let t = Tell::Cuts(self.cuts().clone());
            self.worker()?.send(&t)?;
            self.told[2] = true;
        }
        self.worker()
    }

    fn stop_worker(&mut self) {
        self.worker = None;
        self.worker_gen += 1; // ignore its last words
    }

    fn worker_died(&mut self) {
        self.stop_worker();
        let lost: Vec<_> = self.in_flight.drain().map(|(_, v)| v).collect();
        crate::log(|| format!("worker died, {} jobs lost", lost.len()));
        if let [(rel, key, _)] = lost.as_slice() {
            // Alone in the worker, so this file is what kills it.
            let meta = Meta { error: Some("サムネイル生成中に異常終了しました".into()), ..Default::default() };
            self.finish(rel, *key, ThumbState::Failed, meta);
        } else {
            self.suspects.extend(lost.into_iter().map(|l| l.0));
        }
    }

    fn reply(&mut self, r: Reply) {
        let Some((rel, key, cut)) = self.in_flight.remove(&r.id) else { return };
        if r.busy {
            let n = self.tries.entry(key).or_default();
            *n += 1;
            if *n <= BUSY_RETRIES {
                self.retry.push((Instant::now() + Duration::from_millis(500), rel));
                return;
            }
        }
        self.tries.remove(&key);
        let state = if r.error.is_some() { ThumbState::Failed } else { ThumbState::Ready };
        let meta = Meta {
            // The catalog knows.
            saved: 0,
            width: r.width, height: r.height, channels: r.channels, bits: r.bits, float: r.float, cut: matches!(r.channels, Some(2 | 4)).then_some(cut),
            triangles: r.triangles, vertices: r.vertices, parts: r.parts, error: r.error,
            dress: r.dress.map(|d| Box::new(Dress { materials: d.materials, sign: d.sign, pictures: d.pictures, bases: Some(d.bases), cuts: d.cuts })),
        };
        self.finish(&rel, key, state, meta);
        // What it was drawn with may have changed meanwhile.
        if self.entry(&rel).is_some_and(|e| self.odd(e)) {
            self.mend(|_| false);
        }
    }

    fn finish(&mut self, rel: &str, key: u64, state: ThumbState, meta: Meta) {
        if outside(rel) {
            let Some(e) = self.outside.get_mut(rel).filter(|e| e.key == key) else { return };
            (e.thumb, e.meta) = (state, meta);
            let (e, note) = (e.clone(), self.project.outside_thumb(key).with_extension("json"));
            let _ = note.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(note, serde_json::to_vec(&e.meta).unwrap_or_default());
            return self.send(Event::Thumb(e));
        }
        // The file may have been renamed while it was being rendered; the key stays the same.
        let rel = match self.cat.entries().get(rel) {
            Some(e) if e.key == key => rel.to_string(),
            _ => match self.cat.entries().values().find(|e| e.key == key) {
                Some(e) => e.rel.clone(),
                None => return,
            },
        };
        self.pending.remove(&rel);
        match self.cat.set_thumb(&rel, key, state, Some(meta)) {
            Ok(Some(e)) => self.send(Event::Thumb(e)),
            Ok(None) => {}
            Err(e) => self.send(Event::Error(Some(format!("カタログに書き込めません: {e:#}")))),
        }
    }
}
