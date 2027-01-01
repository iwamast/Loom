//! What is open: browser tabs, each with one or two panes. Only data, nothing about drawing.
use super::*;
use loom_catalog::{PanePref, Scope, TabPref};
use std::sync::atomic::{AtomicUsize, Ordering};

const HISTORY: usize = 100;

fn next_id() -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// One file pane.
pub struct View {
    pub id: usize,
    pub p: PanePref,
    /// What the search box asks for, with the conditions of its panel.
    pub query: Filter,
    /// The kinds and own filters of the row above the files. They wait while there is a search.
    pub filter: Filter,
    pub filters_open: bool,
    /// Files of each kind that the filters look at, and the folder and scope they were counted for.
    pub kinds: [usize; 5],
    /// The same for own filters, by their number.
    pub mine: HashMap<u64, usize>,
    pub counted: Option<(String, Scope)>,
    /// The same kinds where the search looks.
    pub asked: ([usize; 5], Option<(String, Scope)>),
    /// What is listed. Empty while the tab is in the background.
    pub items: Vec<String>,
    /// The textures among them.
    pub sets: sets::Sets,
    pub selected: BTreeSet<String>,
    /// Last clicked item: shift-range anchor and the one shown in the details panel.
    pub anchor: Option<String>,
    pub scroll: UniformListScrollHandle,
    pub slider: Rc<Cell<Bounds<Pixels>>>,
    back: Vec<String>,
    forward: Vec<String>,
}

impl View {
    pub fn new(p: PanePref) -> Self {
        Self {
            id: next_id(), p, query: Filter::default(), filter: Filter::default(), filters_open: false, kinds: [0; 5], mine: HashMap::new(), counted: None, asked: ([0; 5], None), items: vec![], sets: Default::default(), selected: BTreeSet::new(), anchor: None,
            scroll: UniformListScrollHandle::new(), slider: Rc::default(), back: vec![], forward: vec![],
        }
    }

    pub fn searching(&self) -> bool {
        self.query.active()
    }

    /// Where the filters look.
    pub fn row_scope(&self) -> Scope {
        if self.p.below { Scope::Below } else { Scope::Folder }
    }

    /// What decides about the list: the search, or else the filters.
    pub fn asks(&self) -> (&Filter, Scope) {
        if self.searching() { (&self.query, self.p.scope()) } else { (&self.filter, self.row_scope()) }
    }

    pub fn narrowed(&self) -> bool {
        self.asks().0.active()
    }

    /// Whether the list is one of everything below the folder.
    pub fn looks_below(&self) -> bool {
        let (f, scope) = self.asks();
        f.active() && scope == Scope::Below
    }

    /// The list may hold files from below the folder.
    pub fn flat(&self) -> bool {
        let (f, scope) = self.asks();
        places::coll_of(&self.p.folder).is_some() || f.active() && scope != Scope::Folder
    }

    pub fn uncount(&mut self) {
        (self.counted, self.asked.1) = (None, None);
    }

    pub fn to_top(&self) {
        self.scroll.0.borrow().base_handle.set_offset(point(px(0.0), px(0.0)));
    }

    /// Opens another folder and remembers the one before.
    pub fn go(&mut self, rel: String) {
        if rel != self.p.folder {
            self.back.push(std::mem::take(&mut self.p.folder));
            if self.back.len() > HISTORY {
                self.back.remove(0);
            }
            self.forward.clear();
        }
        self.land(rel);
    }

    fn land(&mut self, rel: String) {
        self.p.folder = rel;
        self.selected.clear();
        self.sets.open.clear();
        self.anchor = None;
        self.to_top();
    }

    /// Whether there is a folder to go back or forward to. Deleted ones do not count.
    pub fn can_travel(&self, back: bool, exists: impl Fn(&str) -> bool) -> bool {
        if back { &self.back } else { &self.forward }.iter().any(|r| *r != self.p.folder && exists(r))
    }

    pub fn travel(&mut self, back: bool, exists: impl Fn(&str) -> bool) -> bool {
        let (from, to) = if back { (&mut self.back, &mut self.forward) } else { (&mut self.forward, &mut self.back) };
        while let Some(r) = from.pop() {
            if r != self.p.folder && exists(&r) {
                to.push(std::mem::take(&mut self.p.folder));
                self.land(r);
                return true;
            }
        }
        false
    }
}

pub struct Tab {
    pub id: usize,
    pub panes: Vec<View>,
    /// The pane being worked in.
    pub at: usize,
    /// One above the other instead of side by side.
    pub vertical: bool,
    /// Share of the first pane.
    pub ratio: f32,
    /// Such tabs are left of all others, and do not close.
    pub pinned: bool,
}

impl Tab {
    pub fn new(p: PanePref) -> Self {
        Self { id: next_id(), panes: vec![View::new(p)], at: 0, vertical: false, ratio: 0.5, pinned: false }
    }

    /// None for one without a pane.
    fn load(t: &TabPref) -> Option<Self> {
        let n = t.panes.len().min(2);
        (n > 0).then(|| Self { id: next_id(), panes: t.panes.iter().take(2).cloned().map(View::new).collect(), at: t.at.min(n - 1), vertical: t.vertical, ratio: if t.ratio > 0.0 { t.ratio } else { 0.5 }, pinned: t.pinned })
    }

    /// Splits, or turns an existing split.
    pub fn split(&mut self, vertical: bool) {
        self.vertical = vertical;
        if self.panes.len() == 1 {
            self.panes.push(View::new(self.panes[0].p.clone()));
            (self.at, self.ratio) = (1, 0.5);
        }
    }

    pub fn close_pane(&mut self) {
        if self.panes.len() > 1 {
            self.panes.remove(self.at);
            self.at = 0;
        }
    }
}

/// Never empty.
pub struct Tabs {
    pub list: Vec<Tab>,
    pub at: usize,
}

impl Tabs {
    pub fn load(p: &Prefs) -> Self {
        let mut list: Vec<Tab> = p.tabs.iter().filter_map(Tab::load).collect();
        if list.is_empty() {
            list.push(Tab::new(PanePref::default()));
        }
        let at = p.tab.min(list.len() - 1);
        let now = list[at].id;
        list.sort_by_key(|t| !t.pinned);
        Self { at: list.iter().position(|t| t.id == now).unwrap(), list }
    }

    pub fn save(&self) -> Vec<TabPref> {
        self.list.iter().map(|t| TabPref { panes: t.panes.iter().map(|v| v.p.clone()).collect(), at: t.at, vertical: t.vertical, ratio: t.ratio, pinned: t.pinned }).collect()
    }

    pub fn tab(&self) -> &Tab {
        &self.list[self.at]
    }

    pub fn tab_mut(&mut self) -> &mut Tab {
        &mut self.list[self.at]
    }

    /// Pane `i` of the tab on screen.
    pub fn pane_mut(&mut self, i: usize) -> &mut View {
        &mut self.tab_mut().panes[i]
    }

    pub fn pane(&self, i: usize) -> &View {
        &self.tab().panes[i]
    }

    /// The pane being worked in: search, keys, side bar and details all refer to it.
    pub fn cur(&self) -> &View {
        let t = self.tab();
        &t.panes[t.at]
    }

    pub fn cur_mut(&mut self) -> &mut View {
        let t = self.tab_mut();
        &mut t.panes[t.at]
    }

    pub fn views(&mut self) -> impl Iterator<Item = &mut View> {
        self.list.iter_mut().flat_map(|t| &mut t.panes)
    }

    pub fn add(&mut self) {
        let t = Tab::new(self.cur().p.clone());
        self.put(t);
    }

    /// Right of the current one, and in front.
    fn put(&mut self, t: Tab) {
        self.at = (self.at + 1).max(self.pins());
        self.list.insert(self.at, t);
    }

    /// A saved one.
    pub fn insert(&mut self, t: &TabPref) {
        if let Some(t) = Tab::load(t) {
            self.put(Tab { pinned: false, ..t });
        }
    }

    fn pins(&self) -> usize {
        self.list.iter().take_while(|t| t.pinned).count()
    }

    /// Fixes a tab at the end of the others that are, or lets it go to the start of the rest.
    pub fn turn_pin(&mut self, id: usize) {
        let Some(i) = self.list.iter().position(|t| t.id == id) else { return };
        let to = self.pins() - usize::from(self.list[i].pinned);
        self.list[i].pinned = !self.list[i].pinned;
        self.shift(i, to);
    }

    /// Puts the pane of another tab beside, above or below the one of the current tab. Whether that was possible.
    pub fn join(&mut self, id: usize, vertical: bool, first: bool) -> bool {
        if !self.can_join(id) {
            return false;
        }
        let i = self.list.iter().position(|t| t.id == id).unwrap();
        let v = self.list.remove(i).panes.remove(0);
        self.at -= usize::from(i < self.at);
        let t = self.tab_mut();
        (t.vertical, t.ratio, t.at) = (vertical, 0.5, usize::from(!first));
        t.panes.insert(t.at, v);
        true
    }

    /// The second pane goes into a tab of its own, right of this one. In front stays what was being worked in.
    pub fn apart(&mut self, id: usize) -> bool {
        let Some(i) = self.list.iter().position(|t| t.id == id && t.panes.len() > 1) else { return false };
        let (t, front) = (&mut self.list[i], self.at);
        let (v, second) = (t.panes.remove(1), t.at == 1);
        (t.at, t.vertical, t.ratio) = (0, false, 0.5);
        // Not among those that are pinned.
        let to = (i + 1).max(self.pins());
        self.list.insert(to, Tab { id: next_id(), panes: vec![v], at: 0, vertical: false, ratio: 0.5, pinned: false });
        if front == i && second {
            self.at = to;
        } else if front >= to {
            self.at += 1;
        }
        true
    }

    /// Another tab, and both of one pane.
    pub fn can_join(&self, id: usize) -> bool {
        id != self.tab().id && self.tab().panes.len() == 1 && self.list.iter().any(|t| t.id == id && t.panes.len() == 1 && !t.pinned)
    }

    /// Moves a tab to another place among its like. The current one stays the current one. Whether it moved.
    pub fn order(&mut self, from: usize, to: usize) -> bool {
        let n = self.pins();
        let to = if self.list[from].pinned { to.min(n - 1) } else { to.max(n) };
        self.shift(from, to);
        from != to
    }

    fn shift(&mut self, from: usize, to: usize) {
        let now = self.tab().id;
        let t = self.list.remove(from);
        self.list.insert(to, t);
        self.at = self.list.iter().position(|t| t.id == now).unwrap();
    }

    /// The last tab is replaced by one at the project's root.
    pub fn close(&mut self, id: usize) {
        let Some(i) = self.list.iter().position(|t| t.id == id) else { return };
        let p = PanePref { folder: String::new(), ..self.cur().p.clone() };
        self.list.remove(i);
        if self.list.is_empty() {
            self.list.push(Tab::new(p));
        }
        if i < self.at || self.at == self.list.len() {
            self.at -= 1;
        }
    }

    /// Lists of background tabs are made again when they are shown.
    pub fn rest(&mut self) {
        let at = self.at;
        for (_, t) in self.list.iter_mut().enumerate().filter(|(i, _)| *i != at) {
            t.panes.iter_mut().for_each(|v| {
                v.items = vec![];
                (v.sets.all, v.sets.inner) = Default::default();
            });
        }
    }

    /// Keeps open folders and histories on folders that were moved or renamed.
    pub fn follow(&mut self, moved: &[(String, String)], exists: impl Fn(&str) -> bool) {
        let map: HashMap<&str, &str> = moved.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let place = |r: &mut String| {
            if exists(r) {
                return;
            }
            // The folder itself, or else the nearest folder above that moved.
            let ends = std::iter::once(r.len()).chain(r.rmatch_indices('/').map(|(i, _)| i));
            let new = ends.filter_map(|i| map.get(&r[..i]).map(|to| format!("{to}{}", &r[i..]))).find(|n| exists(n));
            if let Some(n) = new {
                *r = n;
            }
        };
        for v in self.views() {
            v.sets.follow(place);
            place(&mut v.p.folder);
            v.back.iter_mut().chain(&mut v.forward).for_each(place);
        }
    }

    /// Panes whose folder is gone show the nearest one above that is left.
    pub fn climb(&mut self, exists: impl Fn(&str) -> bool) {
        for v in self.views() {
            while !v.p.folder.is_empty() && !exists(&v.p.folder) {
                v.p.folder = v.p.folder.rsplit_once('/').map_or(String::new(), |(d, _)| d.to_string());
            }
        }
    }
}

/// Where the tab dragged from place `at` belongs when the mouse is at `x`; `tabs` are (left, width).
/// It moves only once it would end up below the mouse, so that tabs of unequal width do not flicker.
pub fn drop_place(tabs: &[(f32, f32)], at: usize, x: f32) -> usize {
    let (left, width) = tabs[at];
    let mut to = at;
    if x > left + width {
        while to + 1 < tabs.len() && x > tabs[to + 1].0 + tabs[to + 1].1 - width {
            to += 1;
        }
    } else if x < left {
        while to > 0 && x < tabs[to - 1].0 + width {
            to -= 1;
        }
    }
    to
}

#[cfg(test)]
mod tests {
    use super::*;
    // gpui exports a macro of the same name.
    use core::prelude::v1::test;

    fn view(folder: &str) -> View {
        View::new(PanePref { folder: folder.into(), ..Default::default() })
    }

    #[test]
    fn pinned_tabs_stay_on_the_left() {
        let mut t = Tabs { list: "abcd".chars().map(|c| Tab { panes: vec![view(&c.to_string())], ..Tab::new(PanePref::default()) }).collect(), at: 0 };
        let shown = |t: &Tabs| t.list.iter().enumerate().map(|(i, x)| format!("{}{}{}", if i == t.at { ">" } else { "" }, x.panes[0].p.folder, if x.pinned { "!" } else { "" })).collect::<Vec<_>>().join(" ");
        let id = |t: &Tabs, i: usize| t.list[i].id;
        t.turn_pin(id(&t, 2));
        assert_eq!(shown(&t), "c! >a b d");
        t.turn_pin(id(&t, 3));
        assert_eq!(shown(&t), "c! d! >a b");
        // Each stays among its like.
        assert!(!t.order(1, 3) && !t.order(2, 0) && t.order(0, 3));
        assert_eq!(shown(&t), "d! c! >a b");
        t.at = 0;
        t.add();
        assert_eq!(shown(&t), "d! c! >d a b");
        assert!(!t.can_join(id(&t, 0)) && t.can_join(id(&t, 3)));
        let p = Prefs { tabs: { let mut v = t.save(); v.reverse(); v }, tab: 2, ..Default::default() };
        assert_eq!(shown(&Tabs::load(&p)), "c! d! b a >d");
        t.turn_pin(id(&t, 0));
        assert_eq!(shown(&t), "c! d >d a b");
        t.insert(&p.tabs[4]);
        assert_eq!(shown(&t), "c! d d >d a b");
    }

    #[test]
    fn two_panes_become_two_tabs() {
        let make = |at: usize, front: usize| {
            let two = Tab { id: next_id(), panes: vec![view("a"), view("b")], at, vertical: true, ratio: 0.3, pinned: false };
            let mut t = Tabs { list: vec![Tab::new(PanePref::default()), two, Tab::new(PanePref::default())], at: front };
            let id = t.list[1].id;
            assert!(t.apart(id) && !t.apart(id));
            (t.list.iter().map(|t| t.panes.iter().map(|v| v.p.folder.clone()).collect::<String>()).collect::<Vec<_>>().join(","), t.at)
        };
        assert_eq!([make(0, 1), make(1, 1), make(1, 0), make(0, 2)], [(",a,b,".into(), 1), (",a,b,".into(), 2), (",a,b,".into(), 0), (",a,b,".into(), 3)]);
    }

    #[test]
    fn history_goes_both_ways_and_skips_what_is_gone() {
        let all = |_: &str| true;
        let mut v = view("a");
        v.go("b".into());
        v.go("b".into()); // the same folder again leaves no trace
        v.go("c".into());
        assert!(v.travel(true, all) && v.p.folder == "b");
        assert!(v.travel(true, all) && v.p.folder == "a");
        assert!(!v.can_travel(true, all) && !v.travel(true, all) && v.p.folder == "a");
        assert!(v.travel(false, |r| r != "b") && v.p.folder == "c");
        v.travel(true, all);
        assert_eq!(v.p.folder, "a");
        v.go("d".into());
        assert!(!v.can_travel(false, all));
        assert!(!v.can_travel(true, |r| r != "a"));
    }

    #[test]
    fn renamed_and_deleted_folders_in_every_tab() {
        let mut t = Tabs { list: vec![Tab::new(PanePref::default())], at: 0 };
        t.cur_mut().go("Old/Sub".into());
        t.cur_mut().go("Other".into());
        t.list.push(Tab::new(PanePref { folder: "Old/Sub".into(), ..Default::default() }));
        let moved = [("Old".to_string(), "New".to_string())];
        let now = |r: &str| ["", "New", "New/Sub", "Other"].contains(&r);
        t.follow(&moved, now);
        assert_eq!(t.list[1].panes[0].p.folder, "New/Sub");
        assert!(t.cur_mut().travel(true, now) && t.cur().p.folder == "New/Sub");
        t.climb(|r| r == "New");
        assert_eq!([&t.list[0].panes[0].p.folder, &t.list[1].panes[0].p.folder], ["New", "New"]);
        t.climb(|_| false);
        assert_eq!(t.cur().p.folder, "");
    }

    #[test]
    fn closing_tabs_and_panes_keeps_a_valid_place() {
        let mut t = Tabs::load(&Prefs::default());
        t.cur_mut().go("x".into());
        t.add();
        t.add();
        let ids: Vec<_> = t.list.iter().map(|t| t.id).collect();
        assert_eq!((t.at, t.cur().p.folder.as_str()), (2, "x"));
        t.close(ids[0]);
        assert_eq!((t.at, t.tab().id), (1, ids[2]));
        t.close(ids[2]);
        assert_eq!((t.at, t.tab().id), (0, ids[1]));
        t.close(ids[1]);
        assert_eq!((t.list.len(), t.at, t.cur().p.folder.as_str()), (1, 0, ""));
        t.tab_mut().split(false);
        t.tab_mut().split(true);
        assert!(t.tab().panes.len() == 2 && t.tab().at == 1 && t.tab().vertical);
        t.tab_mut().at = 0;
        let stay = t.pane(1).id;
        t.tab_mut().close_pane();
        t.tab_mut().close_pane();
        assert_eq!((t.tab().panes.len(), t.cur().id), (1, stay));
    }

    #[test]
    fn saved_and_restored() {
        let mut t = Tabs::load(&Prefs::default());
        t.cur_mut().go("a".into());
        t.tab_mut().split(true);
        t.cur_mut().go("b".into());
        t.tab_mut().ratio = 0.3;
        t.add();
        t.at = 0;
        let p = Prefs { tabs: t.save(), tab: t.at, ..Default::default() };
        let u = Tabs::load(&p);
        assert_eq!((u.save(), u.at, u.list.len()), (p.tabs.clone(), 0, 2));
        assert_eq!(u.cur().p.folder, "b");
        let odd = Prefs { tabs: vec![TabPref { at: 9, ..p.tabs[0].clone() }, TabPref { panes: vec![], ..p.tabs[0].clone() }], tab: 7, ..p };
        let u = Tabs::load(&odd);
        assert_eq!((u.at, u.tab().at), (0, 1));
    }

    #[test]
    fn dragged_tabs_do_not_flicker() {
        let tabs = [(0.0, 50.0), (50.0, 200.0), (250.0, 50.0)];
        assert_eq!(drop_place(&tabs, 0, 30.0), 0);
        assert_eq!(drop_place(&tabs, 0, 100.0), 0); // would land away from the mouse
        assert_eq!(drop_place(&tabs, 0, 210.0), 1);
        assert_eq!(drop_place(&tabs, 0, 299.0), 2);
        assert_eq!(drop_place(&tabs, 1, 240.0), 1);
        assert_eq!(drop_place(&tabs, 1, 260.0), 2);
        assert_eq!(drop_place(&tabs, 2, 60.0), 1);
        assert_eq!(drop_place(&tabs, 2, 10.0), 0);
    }
}
