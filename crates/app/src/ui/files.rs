//! File operations: starting them, watching them run, taking them back, renaming in place, cut and paste.
use super::dialog::Dialog;
use super::sidebar::SideRow;
use super::*;
use clio_catalog::{Collection, Done, MyFilter, Place, ShelfItem, ShelfTab};
use clio_files::{Answer, Choice, Clash, Host, Outcome, Step, archive};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Instant;

const UNDOS: usize = 50;
/// The tree of folders, where a view's number is expected.
pub(super) const TREE: usize = 0;

/// The clipboard; tests have one of their own, so that they cannot touch the user's.
#[cfg(not(test))]
use clio_files::clip;
#[cfg(test)]
pub(super) mod clip {
    use std::cell::RefCell;
    use std::path::PathBuf;
    thread_local!(static C: RefCell<(u32, Option<(Vec<PathBuf>, bool)>)> = const { RefCell::new((0, None)) });
    pub fn put(_: isize, p: &[PathBuf], cut: bool) -> Result<u32, String> {
        C.with_borrow_mut(|c| {
            *c = (c.0 + 1, Some((p.to_vec(), cut)));
            Ok(c.0)
        })
    }
    pub fn get(_: isize) -> Result<Option<(Vec<PathBuf>, bool)>, String> {
        Ok(C.with_borrow(|c| c.1.clone()))
    }
    pub fn has_files() -> bool {
        C.with_borrow(|c| c.1.is_some())
    }
    pub fn number() -> u32 {
        C.with_borrow(|c| c.0)
    }
    pub fn clear(_: isize, n: u32) {
        C.with_borrow_mut(|c| if c.0 == n { *c = (n + 1, None) });
    }
}

pub(super) fn can_paste() -> bool {
    clip::has_files()
}

/// The side of a running operation that both threads see.
pub(super) struct Shared {
    id: usize,
    pub cancel: AtomicBool,
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub name: Mutex<String>,
    root: PathBuf,
    notes: Arc<Mutex<Vec<Done>>>,
    tx: futures::channel::mpsc::UnboundedSender<Word>,
}

pub(super) enum Word {
    Ask(usize, Clash, mpsc::Sender<Answer>),
    End(usize, Outcome),
}

/// Path below the project, as the catalog writes it.
pub(super) fn relative(root: &Path, p: &Path) -> Option<String> {
    let r = p.strip_prefix(root).ok()?;
    (!r.as_os_str().is_empty()).then(|| r.to_string_lossy().replace('\\', "/"))
}

impl Shared {
    fn note(&self, d: Done) {
        self.notes.lock().unwrap().push(d);
    }

    /// As the lists of the user write it, in the project or outside.
    fn rel(&self, p: &Path) -> String {
        relative(&self.root, p).unwrap_or_else(|| p.to_string_lossy().trim_start_matches(r"\\?\").replace('\\', "/"))
    }
}

impl Host for Shared {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    fn progress(&self, done: u64, total: u64, name: &str) {
        self.done.store(done, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
        let mut n = self.name.lock().unwrap();
        if *n != name && !name.is_empty() {
            *n = name.into();
        }
    }
    fn ask(&self, c: &Clash) -> Answer {
        let (tx, rx) = mpsc::channel();
        let _ = self.tx.unbounded_send(Word::Ask(self.id, c.clone(), tx));
        // The question goes away with its answer when the operation is cancelled or the window closes.
        rx.recv().unwrap_or(Answer { choice: Choice::Cancel, all: true })
    }
    fn moved(&self, from: &Path, to: &Path) {
        self.note(Done::Moved(self.rel(from), self.rel(to)));
    }
    fn binned(&self, path: &Path, bin: &Path) {
        self.note(Done::Binned(self.rel(path), bin.into()));
    }
    fn restored(&self, bin: &Path, path: &Path) {
        self.note(Done::Restored(bin.into(), self.rel(path)));
    }
}

#[derive(Clone, Copy, PartialEq)]
enum What {
    New,
    Undo,
    Redo,
}

pub(super) struct Job {
    pub id: usize,
    what: What,
    pub title: String,
    pub since: Instant,
    pub shared: Arc<Shared>,
    /// View to select the results in.
    view: usize,
    /// Let the user name the result.
    name_it: bool,
    /// An undo that failed before.
    tried: bool,
    /// Number of the clipboard whose cut files these are.
    cut: Option<u32>,
}

pub(super) enum Act {
    Files(Vec<Step>),
    Tag(clio_catalog::Retag),
    Kept(Back),
}

/// Taken out of a list, with what is needed to put it back.
pub(super) enum Back {
    Coll { id: u64, items: Vec<(usize, Place)> },
    Whole { at: usize, coll: Collection },
    Shelf { tab: u64, at: usize, item: ShelfItem },
    /// And where it was open: part of the shelf and place there.
    ShelfTab { at: usize, tab: ShelfTab, open: Vec<(usize, usize)> },
    /// `ue`: one for materials.
    Filter { at: usize, filter: MyFilter, ue: bool },
    Space { at: usize, space: clio_catalog::Space },
}

struct Undo {
    title: String,
    act: Act,
    /// Failed once already: the next failure drops it, so that it does not block what came before.
    tried: bool,
}

struct Pick {
    view: usize,
    rels: HashSet<String>,
    until: Instant,
    name_it: bool,
}

/// A picture of a set that is to get a new name.
#[derive(Clone)]
pub(super) struct Planned {
    from: PathBuf,
    pub new: String,
    /// Length of what is new in it.
    pub head: usize,
    pub bad: Option<String>,
}

#[derive(Default)]
pub(super) struct Files {
    pub jobs: Vec<Job>,
    next: usize,
    undo: Vec<Undo>,
    redo: Vec<Undo>,
    notes: Arc<Mutex<Vec<Done>>>,
    tx: Option<futures::channel::mpsc::UnboundedSender<Word>>,
    pick: Option<Pick>,
    /// View to bring its first selected item into sight in.
    scroll: Option<usize>,
    /// View (or the tree) and path of what is being renamed.
    pub renaming: Option<(usize, String)>,
    /// What the pictures of a set would be called with the name in the box.
    plan: RefCell<Option<(String, Vec<Planned>)>>,
    /// Files waiting to be moved by a paste, drawn faded.
    cut: Option<(u32, HashSet<String>)>,
    /// Close the window once nothing runs any more.
    pub quitting: bool,
}

impl Main {
    pub(super) fn listen_to_jobs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (tx, mut rx) = unbounded();
        self.files.tx = Some(tx);
        cx.spawn_in(window, async move |this, cx| {
            while let Some(w) = rx.next().await {
                let r = this.update_in(cx, |m, window, cx| {
                    match w {
                        Word::Ask(id, clash, answer) => {
                            if m.files.jobs.iter().any(|j| j.id == id && !j.shared.cancelled()) {
                                m.show_dialog(Dialog::Clash { job: id, clash, answer, all: false }, window, cx);
                            }
                        }
                        Word::End(id, o) => m.job_ended(id, o, window, cx),
                    }
                    cx.notify();
                });
                if r.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn start(&mut self, title: &str, what: What, cx: &mut Context<Self>, f: impl FnOnce(&dyn Host, &Path) -> Outcome + Send + 'static) -> &mut Job {
        let root = self.open.as_ref().map(|o| o.project.root.clone()).unwrap_or_default();
        self.files.next += 1;
        let id = self.files.next;
        let shared = Arc::new(Shared {
            id, root: root.clone(), notes: self.files.notes.clone(), tx: self.files.tx.clone().unwrap(),
            cancel: AtomicBool::new(false), done: AtomicU64::new(0), total: AtomicU64::new(0), name: Mutex::default(),
        });
        let host = shared.clone();
        std::thread::spawn(move || {
            let o = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&*host, &root))).unwrap_or_else(|_| {
                let failed = vec![clio_files::Failure { path: root, why: "内部の問題で止まりました".into() }];
                Outcome { failed, ..Default::default() }
            });
            let _ = host.tx.unbounded_send(Word::End(id, o));
        });
        if self.files.jobs.is_empty() {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_millis(100)).await;
                    let on = this.update(cx, |m, cx| {
                        if m.files.jobs.iter().any(|j| j.since.elapsed() > SHOW_AFTER) {
                            cx.notify();
                        }
                        !m.files.jobs.is_empty()
                    });
                    if !on.unwrap_or(false) {
                        break;
                    }
                }
            })
            .detach();
        }
        (self.error, self.note) = (None, None);
        let view = self.tabs.cur().id;
        self.files.jobs.push(Job { id, what, title: title.into(), since: Instant::now(), shared, view, name_it: false, tried: false, cut: None });
        cx.notify();
        self.files.jobs.last_mut().unwrap()
    }

    /// Passes what was done so far on to the tags.
    pub(super) fn take_notes(&mut self) {
        let v = std::mem::take(&mut *self.files.notes.lock().unwrap());
        if !v.is_empty() {
            for r in [self.marks.apply(&v), self.shelves.apply(&v), self.colls.apply(&v), self.folders.apply(&v)] {
                if let Err(e) = r {
                    self.error = Some(format!("{e:#}"));
                }
            }
        }
    }

    fn job_ended(&mut self, id: usize, o: Outcome, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.files.jobs.iter().position(|j| j.id == id) else { return };
        let j = self.files.jobs.remove(i);
        log(|| format!("{} ended in {:.0} ms: {} steps, {} failed", j.title, j.since.elapsed().as_secs_f64() * 1e3, o.steps.len(), o.failed.len()));
        self.take_notes();
        self.build_side();
        self.count_soon(cx);
        if let Some(o) = &self.open {
            self.outside.refresh(|r| o.project.abs(r));
            self.outside.look_again();
        }
        let verb = match j.what {
            What::New => String::new(),
            What::Undo => "元に戻す: ".into(),
            What::Redo => "やり直し: ".into(),
        };
        let some = !o.steps.is_empty();
        let entry = |steps, tried| Undo { title: j.title.clone(), act: Act::Files(steps), tried };
        let f = &mut self.files;
        if some {
            match j.what {
                What::Undo => f.redo.push(entry(o.steps, false)),
                _ => f.undo.push(entry(o.steps, false)),
            }
            if j.what == What::New {
                f.redo.clear();
            }
            if f.undo.len() > UNDOS {
                f.undo.remove(0);
            }
        }
        if !o.left.is_empty() && !j.tried {
            let e = entry(o.left, true);
            if j.what == What::Undo { f.undo.push(e) } else { f.redo.push(e) }
        }
        if let Some(n) = j.cut.filter(|_| some && !o.cancelled) {
            clip::clear(self.hwnd, n);
        }
        self.note = match (o.cancelled, some) {
            (true, true) => Some(format!("{verb}{}を中止しました（途中までの分は Ctrl+Z で戻せます）", j.title)),
            (true, false) => Some(format!("{verb}{}を中止しました", j.title)),
            (false, true) => Some(format!("{verb}{}が終わりました", j.title)),
            _ => None,
        };
        if let Some(op) = &self.open {
            let rels: HashSet<String> = o.made.iter().map(|p| op.project.rel(p)).filter(|r| !r.is_empty()).collect();
            if !rels.is_empty() {
                self.files.pick = Some(Pick { view: j.view, rels, until: Instant::now() + Duration::from_secs(5), name_it: j.name_it });
                self.settle(window, cx);
            }
        }
        if !o.failed.is_empty() {
            self.show_dialog(Dialog::Failed { title: format!("{verb}{}", j.title), list: o.failed }, window, cx);
        }
        if self.files.quitting && self.files.jobs.is_empty() {
            self.save_prefs();
            window.remove_window();
        }
    }

    /// Selects new files as soon as they are listed.
    pub(super) fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.files.pick else { return };
        let Some(i) = self.tabs.tab().panes.iter().position(|v| v.id == p.view) else {
            self.files.pick = None;
            return;
        };
        // Some of a set: they are shown in it, once no more of it can come.
        let whole = p.until < Instant::now() || p.rels.iter().all(|r| self.entry(r).is_some());
        if self.tabs.tab_mut().panes[i].unfold_for(&p.rels, whole) {
            self.list_pane(i);
        }
        let Some(p) = &self.files.pick else { return };
        let v = &mut self.tabs.tab_mut().panes[i];
        let (found, all) = v.find(&p.rels);
        if let Some(first) = v.items.iter().find(|i| found.contains(*i)).cloned() {
            v.selected = found;
            v.anchor = Some(first.clone());
            self.files.scroll = Some(p.view);
            if all && p.name_it {
                let view = p.view;
                self.start_rename(view, first, window, cx);
            }
        }
        if all || self.files.pick.as_ref().is_some_and(|p| p.until < Instant::now()) {
            self.files.pick = None;
        }
        if let Some(i) = self.files.scroll.take().and_then(|id| self.tabs.tab().panes.iter().position(|v| v.id == id)) {
            let v = self.tabs.pane(i);
            if let Some(n) = v.anchor.as_ref().and_then(|a| v.items.iter().position(|x| x == a)) {
                let row = if v.p.view == ViewMode::Tile { n / self.columns_of(i, window) } else { n };
                v.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
            }
        }
        cx.notify();
    }

    pub(super) fn busy(&self) -> bool {
        !self.files.jobs.is_empty()
    }

    pub(super) fn cancel_job(&mut self, id: usize, cx: &mut Context<Self>) {
        if let Some(j) = self.files.jobs.iter().find(|j| j.id == id) {
            j.shared.cancel.store(true, Ordering::Relaxed);
        }
        self.dialogs.retain(|d| !matches!(d, Dialog::Clash { job, .. } if *job == id));
        cx.notify();
    }

    pub(super) fn forget_undo(&mut self) {
        self.files.undo.clear();
        self.files.redo.clear();
        (self.files.pick, self.files.renaming) = (None, None);
        self.files.notes.lock().unwrap().clear();
    }

    /// What the next undo or redo is about.
    pub(super) fn undo_title(&self, redo: bool) -> Option<&str> {
        if redo { &self.files.redo } else { &self.files.undo }.last().map(|u| u.title.as_str())
    }

    pub(super) fn undo(&mut self, redo: bool, cx: &mut Context<Self>) {
        if self.busy() {
            self.note = Some("処理中は、元に戻す・やり直しはできません".into());
            return cx.notify();
        }
        let Some(u) = (if redo { &mut self.files.redo } else { &mut self.files.undo }).pop() else {
            self.note = Some(if redo { "やり直せる操作はありません" } else { "元に戻せる操作はありません" }.into());
            return cx.notify();
        };
        match u.act {
            Act::Files(steps) => self.start(&u.title, if redo { What::Redo } else { What::Undo }, cx, move |h, _| clio_files::undo(&steps, h)).tried = u.tried,
            Act::Tag(r) if redo => self.retag(&r.from, &r.to, true, cx),
            Act::Tag(r) => self.untag(u.title, r, cx),
            Act::Kept(b) => self.give_back(u.title, b, redo, cx),
        }
    }

    pub(super) fn push_undo(&mut self, title: String, act: Act) {
        self.files.undo.push(Undo { title, act, tried: false });
        if self.files.undo.len() > UNDOS {
            self.files.undo.remove(0);
        }
        self.files.redo.clear();
    }

    /// Puts back what was taken out of a list, or with `redo` takes it out again.
    fn give_back(&mut self, title: String, mut b: Back, redo: bool, cx: &mut Context<Self>) {
        let r = match &mut b {
            Back::Coll { id, items } if redo => {
                let gone: HashSet<&str> = items.iter().map(|x| x.1.path.as_str()).collect();
                self.colls.edit(|c| c.remove(*id, |p| gone.contains(p)).map(drop))
            }
            Back::Coll { id, items } => self.colls.edit(|c| c.put_back(*id, items)),
            Back::Whole { coll, .. } if redo => self.colls.edit(|c| c.delete(coll.id).map(drop)),
            Back::Whole { at, coll } => self.colls.edit(|c| {
                // Its number may have been given to a newer one.
                if c.get(coll.id).is_some() {
                    coll.id = c.list.iter().map(|x| x.id).max()? + 1;
                }
                c.list.insert((*at).min(c.list.len()), coll.clone());
                Some(())
            }),
            Back::Shelf { tab, item, .. } if redo => self.shelves.edit(|x| x.remove(*tab, &item.place.path).map(drop)),
            Back::Shelf { tab, at, item } => self.shelves.edit(|x| x.put_back(*tab, *at, item.clone())),
            Back::ShelfTab { tab, .. } if redo => self.shelves.edit(|x| {
                let i = x.tabs.iter().position(|t| t.id == tab.id)?;
                x.tabs.remove(i);
                Some(())
            }),
            Back::ShelfTab { at, tab, .. } => self.shelves.edit(|x| {
                if x.tab(tab.id).is_some() {
                    tab.id = x.tabs.iter().map(|t| t.id).max()? + 1;
                }
                x.tabs.insert((*at).min(x.tabs.len()), tab.clone());
                Some(())
            }),
            Back::Space { space, .. } if redo => self.spaces.edit(|x| {
                let i = x.list.iter().position(|t| t.id == space.id)?;
                x.list.remove(i);
                Some(())
            }),
            Back::Space { at, space } => self.spaces.edit(|x| {
                if x.get(space.id).is_some() {
                    space.id = x.list.iter().map(|t| t.id).max()? + 1;
                }
                x.list.insert((*at).min(x.list.len()), space.clone());
                Some(())
            }),
            Back::Filter { filter, ue, .. } if redo => self.edit_mine(*ue, |m| {
                let i = m.list.iter().position(|f| f.id == filter.id)?;
                m.list.remove(i);
                Some(())
            }),
            Back::Filter { at, filter, ue } => self.edit_mine(*ue, |m| {
                m.list.insert((*at).min(m.list.len()), filter.clone());
                Some(())
            }),
        };
        if let (Back::Filter { filter, .. }, true) = (&b, redo) {
            let id = filter.id;
            self.tabs.views().for_each(|v| v.filter.my.retain(|f| f.id != id));
        }
        let failed = r.is_err();
        let done = self.kept(r, cx).is_some();
        if done {
            match &b {
                Back::ShelfTab { tab, open, .. } if !redo => self.reopen(tab.id, open),
                Back::ShelfTab { .. } => self.tidy_splits(),
                Back::Filter { ue: true, .. } => self.sift_materials(cx),
                _ => {}
            }
            self.note = Some(format!("{}: {title}が終わりました", if redo { "やり直し" } else { "元に戻す" }));
            let u = Undo { title, act: Act::Kept(b), tried: false };
            if redo { self.files.undo.push(u) } else { self.files.redo.push(u) }
        } else if failed {
            let u = Undo { title, act: Act::Kept(b), tried: false };
            if redo { self.files.redo.push(u) } else { self.files.undo.push(u) }
        } else {
            self.note = Some(format!("{title}は、いまの状態ではもう変わりません"));
        }
        self.relist();
        self.colls_changed(cx);
    }

    /// Asks before two tags become one: files that had both cannot be told apart afterwards, except by undoing it.
    pub(super) fn ask_retag(&mut self, from: &str, to: &str, window: &mut Window, cx: &mut Context<Self>) {
        let low = to.trim().to_lowercase();
        match self.marks.all_tags().iter().find(|t| *t != from && t.to_lowercase() == low).cloned() {
            Some(to) => {
                let n = |t: &str| self.marks.count(t);
                let d = Dialog::Merge { from: from.into(), files: (n(from), n(&to)), to };
                self.show_dialog(d, window, cx);
            }
            None => self.retag(from, to, false, cx),
        }
    }

    /// Renames a tag everywhere, or merges it into another one.
    pub(super) fn retag(&mut self, from: &str, to: &str, again: bool, cx: &mut Context<Self>) {
        let there = self.marks.all_tags().iter().any(|t| t != from && t.to_lowercase() == to.trim().to_lowercase());
        let r = match self.marks.rename_tag(from, to) {
            Ok(Some(r)) => r,
            r => return self.marked(r.map(|_| false), cx),
        };
        let title = if there { format!("タグ「{from}」を「{}」に統合", r.to) } else { format!("タグ「{from}」を「{}」に変更", r.to) };
        self.note = Some(format!("{title}しました（{} 個のファイル）。Ctrl+Z で元に戻せます", listing::thousands(r.files() as u64)));
        self.tag_became(from, &r.to.clone());
        self.files.undo.push(Undo { title, act: Act::Tag(r), tried: false });
        if self.files.undo.len() > UNDOS {
            self.files.undo.remove(0);
        }
        if !again {
            self.files.redo.clear();
        }
        self.marked(Ok(true), cx);
    }

    fn untag(&mut self, title: String, r: clio_catalog::Retag, cx: &mut Context<Self>) {
        match self.marks.undo_rename_tag(&r) {
            Ok(lost) => {
                self.note = Some(match lost {
                    0 => format!("元に戻す: {title}が終わりました"),
                    n => format!("元に戻す: {title}（{n} 個のファイルは見つからず、戻せませんでした）"),
                });
                // Merged tags cannot be told apart in a filter: only a plain renaming is taken back there.
                if !self.marks.all_tags().contains(&r.to) {
                    self.tag_became(&r.to, &r.from);
                }
                self.files.redo.push(Undo { title, act: Act::Tag(r), tried: false });
                self.marked(Ok(true), cx);
            }
            Err(e) => {
                self.files.undo.push(Undo { title, act: Act::Tag(r), tried: false });
                self.marked(Err(e), cx);
            }
        }
    }

    /// Filters and the side bar keep up with a renamed tag.
    fn tag_became(&mut self, from: &str, to: &str) {
        for v in self.tabs.views() {
            if v.query.tags.remove(from) {
                v.query.tags.insert(to.into());
            }
        }
        if self.side_at == Some(SideRow::Tag(from.into())) {
            self.side_at = Some(SideRow::Tag(to.into()));
        }
    }

    // ---- operations ----

    fn paths(&self, rels: &[String]) -> Vec<PathBuf> {
        self.open.as_ref().map_or(vec![], |o| rels.iter().map(|r| o.project.abs(r)).collect())
    }

    pub(super) fn selection(&self) -> Vec<String> {
        self.tabs.cur().chosen()
    }

    pub(super) fn transfer(&mut self, paths: Vec<PathBuf>, to: &str, copy: bool, cx: &mut Context<Self>) {
        let Some(o) = &self.open else { return };
        let to_abs = o.project.abs(to);
        // Results are selected in the pane that shows them.
        let view = self.tabs.tab().panes.iter().find(|v| v.p.folder == to).map(|v| v.id);
        let n = paths.len();
        let j = self.start(&format!("{n} 件の{}", if copy { "コピー" } else { "移動" }), What::New, cx, move |h, root| clio_files::transfer(&paths, &to_abs, copy, Some(root), h));
        j.view = view.unwrap_or(j.view);
    }

    pub(super) fn copy_files(&mut self, rels: &[String], cut: bool, cx: &mut Context<Self>) {
        let v = self.paths(rels);
        if v.is_empty() {
            self.note = Some({
                let k = self.set.keys.of("copy-path");
                if k.is_empty() { "ファイルが選ばれていません".into() } else { format!("ファイルが選ばれていません（パスのコピーは {k}）") }
            });
            return cx.notify();
        }
        match clip::put(self.hwnd, &v, cut) {
            Ok(n) => {
                self.files.cut = cut.then(|| (n, rels.iter().cloned().collect()));
                self.note = Some(format!("{} 件を{}", v.len(), if cut { "切り取りました" } else { "コピーしました" }));
            }
            Err(e) => self.error = Some(e),
        }
        cx.notify();
    }

    pub(super) fn is_cut(&self, rel: &str) -> bool {
        self.files.cut.as_ref().is_some_and(|c| c.1.contains(rel))
    }

    /// Cut files are drawn as usual again once something else is on the clipboard.
    pub(super) fn check_cut(&mut self) {
        if self.files.cut.as_ref().is_some_and(|c| c.0 != clip::number()) {
            self.files.cut = None;
        }
    }

    /// In a collection there is no folder that new files could go into.
    fn no_folder(&mut self, to: &str, cx: &mut Context<Self>) -> bool {
        let no = places::coll_of(to).is_some();
        if no {
            self.note = Some("コレクションの中には、貼り付けやフォルダの作成はできません（追加はドラッグか右クリックから）".into());
            cx.notify();
        }
        no
    }

    pub(super) fn paste(&mut self, to: &str, cx: &mut Context<Self>) {
        if self.no_folder(to, cx) {
            return;
        }
        match clip::get(self.hwnd) {
            Ok(Some((v, cut))) => {
                let n = clip::number();
                self.transfer(v, to, !cut, cx);
                if let Some(j) = self.files.jobs.last_mut().filter(|_| cut) {
                    j.cut = Some(n);
                }
            }
            Ok(None) => self.note = Some("クリップボードにファイルがありません".into()),
            Err(e) => self.error = Some(e),
        }
        cx.notify();
    }

    pub(super) fn delete(&mut self, rels: &[String], cx: &mut Context<Self>) {
        let v = self.paths(rels);
        if !v.is_empty() {
            self.start(&format!("{} 件の削除", v.len()), What::New, cx, move |h, root| clio_files::recycle(&v, Some(root), h));
        }
    }

    pub(super) fn new_folder(&mut self, parent: &str, cx: &mut Context<Self>) {
        if self.no_folder(parent, cx) {
            return;
        }
        let Some(p) = self.paths(&[parent.to_string()]).pop() else { return };
        let here = self.tabs.cur().p.folder == parent;
        self.start("フォルダの作成", What::New, cx, move |h, _| clio_files::new_folder(&p, h)).name_it = here;
    }

    pub(super) fn zip(&mut self, rels: &[String], cx: &mut Context<Self>) {
        let v = self.paths(rels);
        self.start("zip への圧縮", What::New, cx, move |h, _| archive::pack(&v, h));
    }

    pub(super) fn unpack(&mut self, rels: &[String], here: bool, cx: &mut Context<Self>) {
        let v = self.paths(rels);
        let helper = helper();
        self.start(&format!("{} 件の解凍", v.len()), What::New, cx, move |h, root| archive::unpack(&v, here, &helper, Some(root), h));
    }

    // ---- renaming in place ----

    pub(super) fn start_rename(&mut self, view: usize, rel: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.entry(&rel) else { return };
        let name = self.shown_name(e).to_string();
        self.files.plan.take();
        let stem = if e.kind == Kind::Dir || sets::is_set(&rel) { name.len() } else { name.rfind('.').filter(|i| *i > 0).unwrap_or(name.len()) };
        // The box may be below the edge.
        let v = self.tabs.cur();
        if let Some(i) = v.items.iter().position(|r| *r == rel).filter(|_| v.id == view) {
            let row = if v.p.view == ViewMode::Tile { i / self.columns(window) } else { i };
            v.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        }
        self.files.renaming = Some((view, rel));
        self.rename_input.update(cx, |s, cx| {
            s.set_text(&name, cx);
            s.select(0..stem, cx);
            window.focus(&s.focus, cx);
        });
        cx.notify();
    }

    /// F2.
    pub(super) fn rename_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let v = match self.tabs.cur().lone_set() {
            Some(x) => vec![x.entry.rel.clone()],
            None => self.selection(),
        };
        match &v[..] {
            [] => {
                self.note = Some("名前を変えるファイルやフォルダを選んでください".into());
                cx.notify();
            }
            [one] => self.start_rename(self.tabs.cur().id, one.clone(), window, cx),
            _ => {
                self.note = Some("2 件以上の名前は、右クリックメニューのリネームツールで変更できます".into());
                cx.notify();
            }
        }
    }

    /// Ends renaming. With `stay`, a name that cannot be used leaves the box open.
    pub(super) fn finish_rename(&mut self, stay: bool, cx: &mut Context<Self>) -> bool {
        let Some((_, rel)) = self.files.renaming.clone() else { return true };
        let new = self.rename_input.read(cx).text().to_string();
        cx.notify();
        if sets::is_set(&rel) {
            return self.finish_set_name(&rel, &new, stay, cx);
        }
        let same = rel.rsplit('/').next() == Some(&new);
        if let Err(e) = clio_files::check_name(&new).map_err(|e| format!("名前を変更できません: {e}")) {
            if !same {
                self.error = Some(e);
                if stay {
                    return false;
                }
            }
        } else if !same {
            if let Some(p) = self.paths(&[rel]).pop() {
                self.start("名前の変更", What::New, cx, move |h, root| clio_files::rename(&p, &new, Some(root), h));
            }
        }
        self.files.renaming = None;
        true
    }

    fn finish_set_name(&mut self, id: &str, new: &str, stay: bool, cx: &mut Context<Self>) -> bool {
        let v = self.planned(id, new);
        if self.set(id).is_some_and(|x| x.name != new) && !v.is_empty() {
            if v.iter().any(|p| p.bad.is_some()) {
                if stay {
                    return false; // the list below the box says why
                }
                self.error = Some(words::CANNOT_RENAME.into());
            } else {
                let v: Vec<_> = v.into_iter().map(|p| (p.from, p.new)).collect();
                self.start(&listing::fill(words::RENAMING_SET, &[&v.len()]), What::New, cx, move |h, root| clio_files::rename_all(&v, Some(root), h));
            }
        }
        self.files.renaming = None;
        true
    }

    /// What the pictures of a set would be called, and what is against it. Looked up again only for another name.
    pub(super) fn planned(&self, id: &str, new: &str) -> Vec<Planned> {
        if let Some((_, v)) = self.files.plan.borrow().as_ref().filter(|p| p.0 == new) {
            return v.clone();
        }
        let (Some(x), Some(o)) = (self.set(id), &self.open) else { return vec![] };
        let v: Vec<Planned> = x.parts.iter().map(|p| {
            let (from, old) = (o.project.abs(&p.rel), p.rel.rsplit('/').next().unwrap_or(&p.rel));
            let name = format!("{new}{}", &old[p.cut..]);
            let taken = || (name.to_lowercase() != old.to_lowercase() && clio_files::win::exists(&from.with_file_name(&name))).then(|| words::NAME_TAKEN.to_string());
            let bad = clio_files::check_name(new).err().or_else(|| clio_files::check_name(&name).err()).or_else(taken);
            Planned { from, new: name, head: new.len(), bad }
        }).collect();
        self.files.plan.replace(Some((new.into(), v.clone())));
        v
    }

    /// Below the box: all the names as they would be.
    fn name_list(&self, id: &str, cx: &App) -> Div {
        let t = th();
        let rows = self.planned(id, self.rename_input.read(cx).text()).into_iter().map(|p| {
            let bad = p.bad.is_some();
            let (head, end) = p.new.split_at(p.head.min(p.new.len()));
            div().flex().flex_col().child(div().flex().min_w_0()
                .child(div().min_w_0().truncate().text_color(rgb(if bad { t.bad } else { t.strong })).child(head.to_string()))
                .child(div().flex_none().text_color(rgb(if bad { t.bad } else { t.dim })).child(end.to_string())))
                .children(p.bad.map(|b| div().text_size(s(t.size_small)).text_color(rgb(t.bad)).child(b)))
        });
        let list = div().occlude().w(s(360.0)).px(s(10.0)).py(s(8.0)).flex().flex_col().gap(s(4.0)).bg(rgb(t.popup)).border_1().border_color(rgb(t.popup_edge)).rounded(s(t.r_band)).shadow_lg()
            .text_size(s(t.size_list)).font_weight(FontWeight::NORMAL).child(div().text_size(s(t.size_small)).text_color(rgb(t.heading)).child(words::NEW_NAMES)).children(rows);
        // Below the box or, where there is no room, above it: never on it.
        div().absolute().left(px(-4.0)).top_0().child(deferred(anchored().child(div().pt(s(22.0)).pb(s(6.0)).child(list))).with_priority(1))
    }

    /// In place of the name of what is being renamed.
    pub(super) fn rename_box(&self, view: usize, rel: &str, cx: &App) -> Option<Div> {
        let t = th();
        self.files.renaming.as_ref().filter(|r| r.0 == view && r.1 == rel).map(|_| {
            div().relative().children(sets::is_set(rel).then(|| self.name_list(rel, cx))).h(s(18.0)).w_full().min_w_0().px(s(3.0)).rounded(px(2.0)).bg(rgb(t.window)).border_1().border_color(rgb(t.accent)).text_size(s(t.size_list)).text_color(rgb(t.item))
                .child(self.rename_input.clone())
        })
    }

    // ---- the menu of Windows ----

    /// `at` in the window. Nothing it does can stop or crash the app: it is another process.
    pub(super) fn windows_menu(&mut self, rels: &[String], folder: &str, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        self.helper_window("menu", "Windows の右クリックメニュー", rels, folder, at, window, cx);
    }

    /// The window of Explorer about these, or about the folder.
    pub(super) fn properties(&mut self, rels: &[String], folder: &str, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        self.helper_window("properties", "プロパティ", rels, folder, at, window, cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn helper_window(&mut self, what: &'static str, name: &'static str, rels: &[String], folder: &str, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let Some(o) = &self.open else { return };
        let k = window.scale_factor();
        let (x, y) = win::to_screen(self.hwnd, f32::from(at.x) * k, f32::from(at.y) * k);
        let ask = clio_files::MenuAsk { x, y, folder: o.project.abs(folder), paths: self.paths(rels), more: window.modifiers().shift };
        // Tests must not open windows.
        #[cfg(test)]
        {
            let _ = (name, cx);
            self.note = Some(format!("{what}: {} {}", ask.paths.len(), ask.folder.display()));
        }
        #[cfg(not(test))]
        {
            let job = cx.background_executor().spawn(async move { ask_helper(what, &ask) });
            cx.spawn(async move |this, cx| {
                if let Err(e) = job.await {
                    let _ = this.update(cx, |m, cx| {
                        m.error = Some(format!("{name}を出せません: {e}"));
                        cx.notify();
                    });
                }
            })
            .detach();
        }
    }

    // ---- to other places ----

    /// The folder in the pane that is not being worked in.
    pub(super) fn other_folder(&self) -> Option<&str> {
        let t = self.tabs.tab();
        let v = t.panes.get(1 - t.at).filter(|_| t.panes.len() > 1)?;
        Some(v.p.folder.as_str()).filter(|f| places::coll_of(f).is_none())
    }

    pub(super) fn to_other(&mut self, rels: &[String], copy: bool, cx: &mut Context<Self>) {
        let v = self.paths(rels);
        match self.other_folder().map(str::to_string) {
            _ if v.is_empty() => self.note = Some("ファイルやフォルダを選んでください".into()),
            Some(to) => return self.transfer(v, &to, copy, cx),
            None if self.tabs.tab().panes.len() < 2 => self.note = Some("ペインを 2 つに分けると使えます".into()),
            None => self.note = Some("もう一方のペインはコレクションなので、ファイルは入れられません".into()),
        }
        cx.notify();
    }

    /// Into a new folder beside them, which gets its name right away where it can be seen.
    pub(super) fn into_new(&mut self, rels: &[String], cx: &mut Context<Self>) {
        let v = self.paths(rels);
        let Some(first) = rels.first().filter(|_| !v.is_empty()) else {
            self.note = Some("ファイルやフォルダを選んでください".into());
            return cx.notify();
        };
        // Those from several folders meet in the nearest one that holds them all.
        let mut up: Vec<&str> = first.split('/').collect();
        up.pop();
        for r in rels {
            let n = r.split('/').zip(&up).take_while(|(a, b)| a == *b).count();
            up.truncate(n.min(r.split('/').count() - 1));
        }
        let parent = up.join("/");
        let Some(to) = self.paths(std::slice::from_ref(&parent)).pop() else { return };
        let here = self.tabs.cur().p.folder == parent && !self.tabs.cur().flat();
        self.start(&format!("{} 件を新しいフォルダに移動", v.len()), What::New, cx, move |h, root| clio_files::gather(&v, &to, Some(root), h)).name_it = here;
    }

    /// Copies from outside into a folder of the project that the user chooses.
    pub(super) fn into_project(&mut self, rels: &[String], cx: &mut Context<Self>) {
        let (v, hwnd) = (self.paths(rels), self.hwnd);
        let Some(root) = self.open.as_ref().map(|o| o.project.root.clone()) else { return };
        let job = cx.background_executor().spawn(async move { win::pick_folder(hwnd, "プロジェクトの中のコピー先を選ぶ", &root) });
        cx.spawn(async move |this, cx| {
            if let Some(p) = job.await {
                let _ = this.update(cx, |m, cx| m.copy_in(v, &p, cx));
            }
        })
        .detach();
    }

    pub(super) fn copy_in(&mut self, v: Vec<PathBuf>, to: &Path, cx: &mut Context<Self>) {
        let Some(root) = self.open.as_ref().map(|o| &o.project.root) else { return };
        match if to == root { Some(String::new()) } else { relative(root, to) } {
            Some(to) => self.transfer(v, &to, true, cx),
            None => {
                self.error = Some("コピー先に選べるのは、開いているプロジェクトの中のフォルダだけです".into());
                cx.notify();
            }
        }
    }

    pub(super) fn reveal_all(&mut self, rels: &[String], cx: &mut Context<Self>) {
        let mut v = self.paths(rels);
        let Some(dir) = v.first().and_then(|p| p.parent()).map(Path::to_path_buf) else { return };
        let n = v.len();
        v.retain(|p| p.parent() == Some(&dir));
        if v.len() < n {
            self.note = Some(format!("別々のフォルダにあるため、最初のフォルダの {} 件だけを表示します", v.len()));
        }
        #[cfg(not(test))]
        {
            let (tx, rx) = futures::channel::oneshot::channel();
            crate::launch::reveal(v, move |r| drop(tx.send(r)));
            cx.spawn(async move |this, cx| {
                if let Ok(Err(e)) = rx.await {
                    let _ = this.update(cx, |m, cx| {
                        m.error = Some(format!("エクスプローラーで表示できません: {e}"));
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        cx.notify();
    }

    /// Beside what is open now: in the other pane, which is made if there is none.
    pub(super) fn open_beside_pane(&mut self, folder: String, cx: &mut Context<Self>) {
        if self.tabs.tab().panes.len() > 1 { self.activate(1 - self.tabs.tab().at, cx) } else { self.split(false, cx) }
        self.open_place(folder, cx);
    }
}

pub(super) const SHOW_AFTER: Duration = Duration::from_millis(400);

pub(super) fn helper() -> PathBuf {
    let me = std::env::current_exe().unwrap_or_default();
    // Tests run one or more folders further down.
    me.ancestors().skip(1).take(6).map(|d| d.join("clio-helper.exe")).find(|p| p.exists()).unwrap_or_else(|| me.with_file_name("clio-helper.exe"))
}

/// Returns once the menu is on screen, or when it is clear that it will not be.
#[cfg(not(test))]
fn ask_helper(what: &str, ask: &clio_files::MenuAsk) -> Result<(), String> {
    use std::io::{BufRead, Write};
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
    let mut c = std::process::Command::new(helper()).arg(what).creation_flags(0x08000000).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
        .map_err(|_| "補助プログラム（clio-helper.exe）を起動できません")?;
    let _ = unsafe { AllowSetForegroundWindow(c.id()) };
    let mut i = c.stdin.take().unwrap();
    let _ = i.write_all(&serde_json::to_vec(ask).unwrap());
    drop(i);
    let out = c.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        // Extensions write whatever they like here, so only known words count. Reading on keeps them from blocking.
        for l in std::io::BufReader::new(out).split(b'\n').map_while(Result::ok) {
            let l = String::from_utf8_lossy(&l).trim().to_string();
            if l == "shown" || l.starts_with("error ") {
                let _ = tx.send(l);
            }
        }
    });
    match rx.recv_timeout(Duration::from_secs(15)) {
        Ok(l) if l == "shown" => {
            std::thread::spawn(move || c.wait());
            Ok(())
        }
        Ok(l) => {
            let _ = c.wait();
            Err(l.trim_start_matches("error ").into())
        }
        Err(e) => {
            let _ = c.kill();
            let _ = c.wait();
            Err(if e == mpsc::RecvTimeoutError::Timeout { "応答がないため中止しました（ほかのソフトの拡張が原因の可能性があります）" } else { "途中で落ちました（ほかのソフトの拡張が原因の可能性があります）" }.into())
        }
    }
}
