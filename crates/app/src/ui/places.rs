//! Places other than folders of the project: collections, and folders outside of it. Colours of folders too.
//!
//! A pane names what it shows by one text: a path below the root, a path as `outside` tells, or `::` and a collection.
use super::files::{Act, Back};
use super::frame::{button, text};
use super::sidebar::SideRow;
use super::*;
use crate::outside::{News, Seen, State};
use loom_catalog::{Collections, External, Kept, Place, Rule, Store, is_program, outside};

pub(super) const COLL: &str = "::";
/// Places to drop files on that are no folders.
pub(super) const TO_SHELF: &str = "::+shelf";
pub(super) const TO_COLL: &str = "::+coll";
pub(super) const TO_OUTSIDE: &str = "::+outside";
/// Collections that are always there.
pub(super) const AUTO: [(&str, &str); 2] = [("recent", "最近追加"), ("untagged", "未タグ")];
const NEW_DAYS: i64 = 7;
/// Why a link to something outside of the project is not like others.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Trouble {
    Gone,
    /// Its drive is not there.
    Away,
    /// A folder that is there, but in none that is registered.
    Loose,
}

impl Trouble {
    pub(super) fn text(self) -> &'static str {
        match self {
            Self::Gone => "見つかりません",
            Self::Away => "今は確かめられません（ドライブやネットワークにつながっていないようです）",
            Self::Loose => "外部フォルダの登録が外れています（開くと、登録し直せます）",
        }
    }
}

/// Colours offered for folders, after those of Unreal Engine.
pub(super) const COLORS: [(&str, u32); 9] = [
    ("青", 0x0047a0), ("水色", 0x0089a0), ("緑", 0x375603), ("黄", 0xb59b1c), ("橙", 0xe1750b), ("赤", 0xa02c2c), ("ピンク", 0xb0527f), ("紫", 0x6b4aa0), ("灰", 0x4e534d),
];

/// The collection that a pane's text means.
pub(super) fn coll_of(folder: &str) -> Option<&str> {
    folder.strip_prefix(COLL)
}

/// Whether a pane can still show this.
pub(super) fn there(r: &str, all: &Entries, colls: &Collections, ext: &External) -> bool {
    if let Some(c) = coll_of(r) {
        AUTO.iter().any(|a| a.0 == c) || c.parse().is_ok_and(|i| colls.get(i).is_some())
    } else if outside(r) {
        ext.root_of(r).is_some()
    } else {
        r.is_empty() || all.get(r).is_some_and(|e| e.kind == Kind::Dir)
    }
}

/// Top and bottom of a folder's front, then of its tab.
pub(super) fn shades(c: u32) -> [u32; 4] {
    [1.0, 0.92, 0.88, 0.80].map(|k| (0..3).fold(0, |v, i| v | ((((c >> (8 * i)) & 0xff) as f32 * k).round() as u32) << (8 * i)))
}

impl Main {
    pub(super) fn entry(&self, rel: &str) -> Option<&Entry> {
        if super::sets::is_set(rel) {
            return self.set(rel).map(|x| &x.entry);
        }
        if outside(rel) { self.outside.get(rel) } else { self.entries.get(rel) }
    }

    /// Whether it can be a favourite or go onto the shelf as what it is.
    pub(super) fn can_link(&self, rel: &str) -> bool {
        if outside(rel) { self.external.root_of(rel).is_some() } else { self.entries.contains_key(rel) }
    }

    /// What keeps a link to something outside of the project from working like one into it.
    pub(super) fn trouble(&self, rel: &str) -> Option<Trouble> {
        if !outside(rel) {
            return None;
        }
        match (self.entry(rel), self.outside.seen(rel)) {
            (Some(e), _) => (e.kind == Kind::Dir && self.external.root_of(rel).is_none()).then_some(Trouble::Loose),
            (None, Some(Seen::Gone)) => Some(Trouble::Gone),
            // A program is started, not looked into: for it both are the same.
            (None, Some(Seen::Away)) => Some(if is_program(rel) { Trouble::Gone } else { Trouble::Away }),
            _ => None,
        }
    }

    /// Asks the disk about links that lead out of the project, now and then while they are on screen.
    pub(super) fn look_for_links(&mut self, shelved: impl Iterator<Item = String>) {
        let Some(o) = &self.open else { return };
        let fav = self.marks.favorites().iter().map(|f| &f.path).filter(|p| outside(p)).cloned();
        let v: HashSet<String> = shelved.filter(|p| outside(p)).chain(fav).collect();
        if !v.is_empty() {
            self.outside.look_for(v.into_iter().collect(), |r| o.project.abs(r));
        }
    }

    /// Finds out in the background what those outside of the project are that no list has. Then `f` gets all that are
    /// known. Tells whether that was needed.
    pub(super) fn learn(&mut self, rels: &[String], cx: &mut Context<Self>, f: impl FnOnce(&mut Self, Vec<String>, &mut Context<Self>) + 'static) -> bool {
        let Some(o) = &self.open else { return false };
        let ask: Vec<_> = rels.iter().filter(|r| outside(r) && !is_program(r) && self.entry(r).is_none()).map(|r| (r.clone(), o.project.abs(r))).collect();
        if ask.is_empty() {
            return false;
        }
        let (rels, root) = (rels.to_vec(), o.project.root.clone());
        let (tx, rx) = futures::channel::oneshot::channel();
        // They may be on several drives.
        std::thread::spawn(move || drop(tx.send(ask.into_iter().flat_map(|x| crate::outside::see_all(vec![x])).collect::<Vec<_>>())));
        cx.spawn(async move |this, cx| {
            let Ok(found) = rx.await else { return };
            let _ = this.update(cx, |m, cx| {
                if m.open.as_ref().is_none_or(|o| o.project.root != root) {
                    return;
                }
                m.outside.take_seen(found);
                let v: Vec<_> = rels.into_iter().filter(|r| !outside(r) || is_program(r) || m.entry(r).is_some()).collect();
                if v.is_empty() {
                    m.note = Some("見つからないか、今は開けない場所です".into());
                } else {
                    f(m, v, cx);
                }
                cx.notify();
            });
        })
        .detach();
        true
    }

    pub(super) fn tint(&self, dir: &str) -> u32 {
        self.tried(dir).or(self.folders.color(dir)).unwrap_or(th().folder[0])
    }

    /// What a tab or a button calls it.
    pub(super) fn place_name(&self, folder: &str) -> String {
        match coll_of(folder) {
            Some(c) => self.coll_name(c),
            None if folder.is_empty() => self.open.as_ref().map_or(String::new(), |o| o.project.name.clone()),
            None if folder.ends_with(':') => format!("{folder}\\"),
            None => folder.rsplit('/').next().unwrap().into(),
        }
    }

    pub(super) fn place_text(&self, folder: &str) -> String {
        match (coll_of(folder), &self.open) {
            (Some(c), _) => format!("コレクション「{}」", self.coll_name(c)),
            (None, Some(o)) => o.project.display_path(folder, self.prefs.full_paths),
            _ => String::new(),
        }
    }

    pub(super) fn load_places(&mut self, project: &Project) {
        fn load<D: Kept>(p: &Project, notes: &mut Vec<String>) -> Store<D> {
            let (s, note) = Store::load(&p.pref_dir);
            notes.extend(note);
            s
        }
        let mut notes = vec![];
        self.shelves = load(project, &mut notes);
        self.colls = load(project, &mut notes);
        self.folders = load(project, &mut notes);
        self.external = load(project, &mut notes);
        self.spaces = load(project, &mut notes);
        self.opened = load(project, &mut notes);
        self.places_changed();
        let mut all = self.error.take().into_iter().chain(notes).collect::<Vec<_>>();
        self.error = (!all.is_empty()).then(|| if all.len() == 1 { all.remove(0) } else { all.join("　") });
    }

    /// Of no project.
    pub(super) fn forget_places(&mut self) {
        (self.shelves, self.colls, self.folders) = Default::default();
        (self.external, self.spaces, self.opened) = Default::default();
        self.places_changed();
    }

    fn places_changed(&mut self) {
        self.visits.clear();
        (self.tabs_before, self.tab_gone) = (None, None);
        self.outside.tend(&HashSet::new(), &HashSet::new(), |_| PathBuf::new());
        self.outside.forget_seen();
        (self.shelf.at, self.counts, self.counting) = (None, HashMap::new(), false);
    }

    /// Shows what went wrong, or that something changed. Returns what the edit gave.
    pub(super) fn kept<R>(&mut self, r: anyhow::Result<Option<R>>, cx: &mut Context<Self>) -> Option<R> {
        cx.notify();
        match r {
            Ok(r) => r,
            Err(e) => {
                self.error = Some(format!("{e:#}"));
                None
            }
        }
    }

    // ---- what a pane lists ----

    /// Everything the pane looks at, and the length of the start of each path that is not searched.
    pub(super) fn seen_by(&self, dir: &str, scope: Scope) -> (Vec<&Entry>, usize) {
        if scope == Scope::Project {
            return (filter::searched(&self.entries, "", scope), 0);
        }
        if let Some(c) = coll_of(dir) {
            return (self.coll_files(c), 0);
        }
        let map = match self.outside.walk(dir) {
            _ if !outside(dir) => &self.entries,
            Some(w) if scope == Scope::Below => &w.entries,
            _ => self.outside.entries(),
        };
        // Without a search nothing is known of its sub-folders.
        (filter::searched(map, dir, scope), if dir.is_empty() { 0 } else { dir.len() + 1 })
    }

    fn coll_files(&self, id: &str) -> Vec<&Entry> {
        let files = || self.entries.values().filter(|e| e.kind != Kind::Dir);
        match id {
            "recent" => {
                let from = filter::clock().0 - NEW_DAYS * filter::DAY;
                files().filter(|e| e.added >= from).collect()
            }
            "untagged" => files().filter(|e| self.marks.tags(&e.rel).next().is_none()).collect(),
            _ => {
                let Some(c) = id.parse().ok().and_then(|i| self.colls.get(i)) else { return vec![] };
                let Some(r) = &c.rule else { return c.items.iter().filter_map(|p| self.entries.get(&p.path)).collect() };
                self.rule_files(r)
            }
        }
    }

    // ---- collections ----

    pub(super) fn coll_name(&self, id: &str) -> String {
        AUTO.iter().find(|a| a.0 == id).map(|a| a.1.to_string()).or_else(|| Some(self.colls.get(id.parse().ok()?)?.name.clone())).unwrap_or_default()
    }

    /// Filled by the app: nothing can be put in or taken out by hand.
    pub(super) fn is_auto(&self, id: &str) -> bool {
        id.parse().ok().and_then(|i| self.colls.get(i)).is_none_or(|c| c.rule.is_some())
    }

    /// Number of the collection the current pane shows, if its contents are chosen by hand.
    pub(super) fn own_coll(&self) -> Option<u64> {
        let c = coll_of(&self.tabs.cur().p.folder).filter(|c| !self.is_auto(c))?;
        c.parse().ok()
    }

    /// Files of a collection that are gone.
    pub(super) fn lost_in(&self, id: &str) -> usize {
        self.counts.get(id).map_or(0, |c| c.1)
    }

    /// Counting looks at every file, so it waits until things have calmed down.
    pub(super) fn count_soon(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.counting, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(200)).await;
            let _ = this.update(cx, |m, cx| {
                m.counting = false;
                m.count_colls();
                cx.notify();
            });
        })
        .detach();
    }

    fn count_colls(&mut self) {
        if !self.loaded {
            return;
        }
        let t = std::time::Instant::now();
        let gone = |id: &str| id.parse().ok().and_then(|i| self.colls.get(i)).map_or(0, |c| c.items.iter().filter(|p| !self.entries.contains_key(&p.path)).count());
        let ids = AUTO.iter().map(|a| a.0.to_string()).chain(self.colls.list.iter().map(|c| c.id.to_string()));
        self.counts = ids.map(|i| (i.clone(), (self.coll_files(&i).len(), gone(&i)))).collect();
        log(|| format!("collections counted in {:.1} ms", t.elapsed().as_secs_f64() * 1e3));
    }

    /// After the contents of collections may have changed.
    pub(super) fn colls_changed(&mut self, cx: &mut Context<Self>) {
        if (0..self.tabs.tab().panes.len()).any(|i| coll_of(&self.tabs.pane(i).p.folder).is_some()) {
            self.relist();
        }
        self.build_side();
        self.count_soon(cx);
        cx.notify();
    }

    fn places_of(&self, rels: &[String]) -> Vec<Place> {
        rels.iter().filter_map(|r| self.entries.get(r)).filter(|e| e.kind != Kind::Dir).map(Place::of).collect()
    }

    pub(super) fn collect(&mut self, id: u64, rels: &[String], cx: &mut Context<Self>) {
        let v = self.places_of(rels);
        let (name, n) = (self.coll_name(&id.to_string()), v.len());
        if n == 0 {
            self.note = Some("コレクションに入れられるのは、プロジェクトの中のファイルだけです".into());
            return cx.notify();
        }
        let r = self.colls.edit(|c| c.add(id, &v));
        if let Some(k) = self.kept(r, cx) {
            self.note = Some(format!("コレクション「{name}」に {} 件を追加しました", listing::thousands(k as u64)));
            self.colls_changed(cx);
        } else if self.error.is_none() {
            self.note = Some(format!("コレクション「{name}」にもう入っています"));
        }
    }

    pub(super) fn uncollect(&mut self, id: u64, rels: &[String], cx: &mut Context<Self>) {
        let gone: HashSet<&str> = rels.iter().map(String::as_str).collect();
        self.uncollect_if(id, |p| gone.contains(p), cx);
    }

    pub(super) fn uncollect_lost(&mut self, id: u64, cx: &mut Context<Self>) {
        let all: HashSet<String> = self.colls.get(id).into_iter().flat_map(|c| &c.items).filter(|p| !self.entries.contains_key(&p.path)).map(|p| p.path.clone()).collect();
        self.uncollect_if(id, |p| all.contains(p), cx);
    }

    fn uncollect_if(&mut self, id: u64, gone: impl Fn(&str) -> bool, cx: &mut Context<Self>) {
        let r = self.colls.edit(|c| c.remove(id, gone));
        let Some(items) = self.kept(r, cx) else {
            if self.error.is_none() {
                self.note = Some("このコレクションに入っているものが選ばれていません".into());
            }
            return;
        };
        let title = format!("{} 件をコレクション「{}」から外す", listing::thousands(items.len() as u64), self.coll_name(&id.to_string()));
        self.took(title, Back::Coll { id, items });
        self.colls_changed(cx);
    }

    /// Notes what was taken out of a list, so that it can be put back.
    pub(super) fn took(&mut self, title: String, b: Back) {
        self.note = Some(format!("{title}：終わりました（ファイルはそのままです。Ctrl+Z で元に戻せます）"));
        self.push_undo(title, Act::Kept(b));
    }

    /// A new collection with these files in it, whose name is typed at once.
    pub(super) fn new_coll(&mut self, rels: &[String], window: &mut Window, cx: &mut Context<Self>) {
        let v = self.places_of(rels);
        let r = self.colls.edit(|c| {
            let id = c.create("新しいコレクション", None);
            c.add(id, &v);
            Some(id)
        });
        self.name_coll(r, window, cx);
    }

    fn name_coll(&mut self, r: anyhow::Result<Option<u64>>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.kept(r, cx) else { return };
        self.show_section(sidebar::Section::Collections);
        self.colls_changed(cx);
        self.start_naming(SideRow::Coll(id.to_string()), window, cx);
    }

    /// The current search, or without one the filters, as a collection that fills itself.
    pub(super) fn save_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let v = self.tabs.cur();
        if v.narrowed() && self.is_rule(&v.p.folder) && v.asks().1 != Scope::Project {
            return self.add_to_rule(cx);
        }
        let (dir, (f, scope)) = (&v.p.folder, v.asks());
        let why = if !f.active() {
            Some("先に、検索かフィルタで絞り込んでください")
        } else if scope != Scope::Project && (coll_of(dir).is_some() || outside(dir)) {
            Some("オートコレクションにできるのは、プロジェクトのフォルダでの絞り込みだけです")
        } else {
            None
        };
        if let Some(w) = why {
            self.note = Some(w.into());
            return cx.notify();
        }
        let dir = (scope != Scope::Project && !(dir.is_empty() && scope == Scope::Below)).then(|| self.entries.get(dir).map_or_else(|| Place::at(dir), Place::of));
        let mut names: Vec<String> = f.my.iter().map(|f| f.name.clone()).chain(f.tags.iter().cloned()).collect();
        names.extend(Some(f.text.trim().to_string()).filter(|t| !t.is_empty()));
        let name = if names.is_empty() { "オートコレクション".into() } else { names.join("・") };
        let rule = Rule { dir, deep: scope == Scope::Below, from: None, days: 0, filter: serde_json::to_value(f).unwrap() };
        let r = self.colls.edit(|c| Some(c.create(&name, Some(rule))));
        self.name_coll(r, window, cx);
    }

    pub(super) fn delete_coll(&mut self, id: &str, cx: &mut Context<Self>) {
        let Ok(n) = id.parse() else {
            self.note = Some("最初からあるコレクションは削除できません".into());
            return cx.notify();
        };
        let r = self.colls.edit(|c| c.delete(n));
        if let Some((at, c)) = self.kept(r, cx) {
            let place = format!("{COLL}{n}");
            let r = self.folders.edit(|f| f.set_shown(&place, None));
            self.kept(r, cx);
            self.took(format!("コレクション「{}」の削除", c.name), Back::Whole { at, coll: c });
            self.relist();
            self.colls_changed(cx);
        }
    }

    pub(super) fn open_place(&mut self, folder: String, cx: &mut Context<Self>) {
        self.clear_filter(cx);
        self.go(folder, cx);
    }

    // ---- colours ----

    pub(super) fn paint(&mut self, dirs: &[String], color: Option<u32>, cx: &mut Context<Self>) {
        let r = self.folders.edit(|f| f.set_color(dirs, color));
        self.kept(r, cx);
    }

    // ---- folders outside of the project ----

    /// Reads folders that came into view and forgets those that left it.
    pub(super) fn tend_outside(&mut self) {
        if self.external.dirs.is_empty() && self.outside.is_idle() {
            return;
        }
        let Some(o) = &self.open else { return };
        let (mut dirs, mut walks) = (HashSet::new(), HashSet::new());
        for v in &self.tabs.tab().panes {
            let d = &v.p.folder;
            if outside(d) && self.external.root_of(d).is_some() {
                dirs.insert(d.clone());
                if v.looks_below() {
                    walks.insert(d.clone());
                }
            }
        }
        // Only what can be seen in the tree: every folder above must be unfolded too.
        for d in self.expanded.iter().filter(|d| outside(d)) {
            if let Some(root) = self.external.root_of(d) {
                let mut up = std::iter::successors(Some(d.as_str()), |r| r.rsplit_once('/').map(|x| x.0)).take_while(|r| r.len() >= root.len());
                if up.all(|r| self.expanded.contains(r)) {
                    dirs.insert(d.clone());
                }
            }
        }
        self.outside.tend(&dirs, &walks, |r| o.project.abs(r));
    }

    pub(super) fn listen_outside(rx: futures::channel::mpsc::UnboundedReceiver<News>, window: &mut Window, cx: &mut Context<Self>) {
        let mut rx = rx;
        cx.spawn_in(window, async move |this, cx| {
            while let Some(n) = rx.next().await {
                if this.update_in(cx, |m, w, cx| m.outside_news(n, w, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        // Not every drive tells about changes.
        cx.observe_window_activation(window, |m, w, cx| {
            if w.is_window_active() {
                m.take_settings(w, cx);
                m.icons_again(cx);
                if m.ue.front || m.ue.uproject.is_some() {
                    m.look_for_materials(cx);
                }
            }
            if let (true, Some(o)) = (w.is_window_active(), &m.open) {
                m.outside.retry(|r| o.project.abs(r));
            }
        })
        .detach();
    }

    fn outside_news(&mut self, n: News, window: &mut Window, cx: &mut Context<Self>) {
        let (changed, single) = (matches!(n, News::Changed(_)), matches!(n, News::Seen { .. }));
        let Some(dir) = self.outside.take(n) else {
            if single {
                cx.notify();
            }
            return;
        };
        if changed {
            if self.outside_changed.insert(dir.clone()) {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(200)).await;
                    let _ = this.update(cx, |m, _| {
                        m.outside_changed.remove(&dir);
                        if let Some(o) = m.open.as_ref().filter(|_| m.outside.has(&dir)) {
                            m.outside.read(&dir, o.project.abs(&dir));
                        }
                    });
                })
                .detach();
            }
            return;
        }
        for i in 0..self.tabs.tab().panes.len() {
            if self.tabs.pane(i).p.folder == dir {
                self.tabs.tab_mut().panes[i].uncount();
                self.list_pane(i);
            }
        }
        // What went from the list may be a favourite.
        self.outside.look_again();
        self.build_tree();
        self.settle(window, cx);
        self.sync_quick(cx);
        self.sync_models(cx);
        cx.notify();
    }

    pub(super) fn pick_outside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: true, prompt: Some("外部フォルダに登録するフォルダを選ぶ".into()) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(p))) = rx.await {
                let _ = this.update(cx, |m, cx| m.add_outside(&p, cx));
            }
        })
        .detach();
    }

    /// Dropped paths: whether they are folders is asked in the background, where a slow drive does no harm.
    pub(super) fn drop_outside(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let job = cx.background_executor().spawn(async move { paths.into_iter().filter(|p| p.is_dir()).collect::<Vec<_>>() });
        cx.spawn(async move |this, cx| {
            let v = job.await;
            let _ = this.update(cx, |m, cx| {
                if v.is_empty() {
                    m.note = Some("登録できるのはフォルダだけです".into());
                    return cx.notify();
                }
                m.add_outside(&v, cx)
            });
        })
        .detach();
    }

    pub(super) fn add_outside(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let Some(o) = &self.open else { return };
        let v: Vec<String> = paths.iter().map(|p| o.project.rel(p)).filter(|r| outside(r)).collect();
        if v.is_empty() {
            self.note = Some("プロジェクトの中のフォルダです（「プロジェクトのフォルダ」から開けます）".into());
            return cx.notify();
        }
        let r = self.external.edit(|e| {
            let n = e.dirs.len();
            for r in v {
                if !e.dirs.iter().any(|d| d.to_lowercase() == r.to_lowercase()) {
                    e.dirs.push(r);
                }
            }
            Some(e.dirs.len() - n).filter(|n| *n > 0)
        });
        if self.kept(r, cx).is_some() {
            self.show_section(sidebar::Section::Outside);
            self.build_tree();
        } else if self.error.is_none() {
            self.note = Some("もう登録されています".into());
        }
    }

    pub(super) fn drop_root(&mut self, dir: &str, cx: &mut Context<Self>) {
        let r = self.external.edit(|e| {
            let i = e.dirs.iter().position(|d| d == dir)?;
            Some(e.dirs.remove(i))
        });
        if self.kept(r, cx).is_some() {
            self.note = Some("外部フォルダの登録を外しました（フォルダはそのままです。お気に入りとシェルフの項目も残ります）".into());
            self.expanded.retain(|d| !outside(d) || self.external.root_of(d).is_some());
            self.relist();
        }
    }

    /// Below the toolbar of a pane that shows no folder of the project: what is different here.
    pub(super) fn place_bar(&self, p: usize, cx: &mut Context<Self>) -> Option<Div> {
        let t = th();
        let v = self.tabs.pane(p);
        let bar = || div().flex_none().flex().items_center().gap(s(8.0)).min_h(s(26.0)).px(s(10.0)).bg(rgb(t.side)).border_b_1().border_color(rgb(t.edge)).text_size(s(t.size_small)).quiet(t.dim);
        if let Some(c) = coll_of(&v.p.folder) {
            let auto = self.is_auto(c);
            let help = match c {
                "recent" => "7 日以内にプロジェクトに加わったファイルが、自動で集まります。",
                "untagged" => "タグの付いていないファイルが、自動で集まります。",
                _ if auto => "条件に合うファイルが、自動で集まります。手での追加や除外はできません。",
                _ => "Delete キーで、選んだファイルをコレクションから外します（ファイルは消えません）。",
            };
            let help = self.help_in(["collection-help", "collection-help-2"][p], "コレクション", &[help, "ファイルをごみ箱へ入れるときは、右クリックのメニューを使います。"], 320.0, true, cx);
            let lost = self.lost_in(c);
            let id = c.parse().ok();
            return Some(
                bar().child(icon(if auto { "auto" } else { "boxes" }, 12.0, t.dim)).child(text(if auto { "自動のコレクション" } else { "コレクション" }).flex_1().min_w_0())
                    .when(lost > 0, |d| d.child(text(format!("⚠ {} 件は見つかりません", listing::thousands(lost as u64))).flex_none().text_color(rgb(t.warn)))
                        .child(button("drop-lost", "見つからない分を外す").on_click(cx.listener(move |m, _, _, cx| if let Some(id) = id { m.uncollect_lost(id, cx) }))))
                    .child(help),
            );
        }
        if !outside(&v.p.folder) {
            return None;
        }
        let dir = v.p.folder.clone();
        // Its path says already that it is outside.
        let walk = self.outside.walk(&dir).filter(|w| v.looks_below() && (!w.over || w.stopped || w.entries.len() >= crate::outside::MOST))?;
        let (help, busy) = match walk {
            w if !w.over && !w.stopped => (format!("サブフォルダを探しています… {} 個を確認", listing::thousands(w.entries.len() as u64)), true),
            w if w.stopped => (format!("途中で中止しました（{} 個まで確認）", listing::thousands(w.entries.len() as u64)), false),
            w => (format!("多すぎるため、{} 個で止めました。フォルダを絞ってください", listing::thousands(w.entries.len() as u64)), false),
        };
        let about = self.help_in(["outside-help", "outside-help-2"][p], "外部フォルダ", &["プロジェクトの外のフォルダでは、タグ・コレクションは使えません。お気に入りとシェルフには置けます。"], 320.0, true, cx);
        Some(bar().child(icon("folder-line", 12.0, t.dim)).child(text(help).flex_1().min_w_0()).when(busy, |d| {
            d.child(button("stop-walk", "中止").on_click(cx.listener(move |m, _, _, cx| {
                m.outside.stop(&dir);
                cx.notify();
            })))
        }).child(about))
    }

    /// What an empty pane says, and a button to try again.
    pub(super) fn outside_hint(&self, p: usize, cx: &mut Context<Self>) -> Option<(String, Option<Stateful<Div>>)> {
        let v = self.tabs.pane(p);
        let dir = v.p.folder.clone();
        if !outside(&dir) || v.searching() && v.p.scope() == Scope::Project {
            return None;
        }
        match self.outside.state(&dir) {
            State::Ready if self.outside.walk(&dir).is_some_and(|w| !w.over && !w.stopped) && v.narrowed() => Some(("探しています…".into(), None)),
            State::Ready => None,
            State::Reading(t) if t > Duration::from_secs(3) => Some(("応答を待っています…（切断されているか、眠っているドライブかもしれません。ほかの操作は続けられます）".into(), None)),
            State::Reading(_) => Some(("読み込み中…".into(), None)),
            State::Failed(e) => Some((format!("フォルダを開けません: {e}"), Some(button("again", "もう一度読む").on_click(cx.listener(move |m, _, _, cx| {
                if let Some(o) = &m.open {
                    m.outside.read(&dir, o.project.abs(&dir));
                }
                cx.notify();
            }))))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::shades;
    use core::prelude::v1::test;

    #[test]
    fn folder_shades() {
        assert_eq!(shades(0xa07e4a), [0xa07e4a, 0x937444, 0x8d6f41, 0x80653b]);
    }
}
