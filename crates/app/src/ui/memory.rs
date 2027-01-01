//! How each folder is shown: remembered for the folder, or the same for all.
//!
//! A pane keeps its own view as long as it shows a folder; what is remembered counts when a folder is opened.
//! So two panes, or two tabs, can show one folder in different ways.
use super::*;
use crate::settings::ListLook;
use loom_catalog::{PanePref, Seen, SortKey, View};

/// The column that is always there, and gets the width that is left.
pub(super) const NAME: &str = "name";
/// Every column from left to right, until the user moves one: id, name, width. For the name that is the least.
/// The first ones are shown until the user chooses.
pub(super) const COLUMNS: [(&str, &str, f32); 9] = [
    (NAME, "名前", 120.0), ("time", "更新日時", 108.0), ("size", "サイズ", 64.0), ("kind", "種類", 64.0), ("tags", "タグ", 120.0),
    ("dims", "解像度", 92.0), ("tris", "ポリ数", 76.0), ("path", "パス", 150.0), ("added", "追加日時", 108.0),
];
const USUAL: usize = 4;

/// What can be below the name of a tile. The first one is, until the user chooses.
pub(super) const TILE_LINES: [(&str, &str); 5] = [("kind", "種類"), ("dims", "解像度"), ("time", "更新日時"), ("size", "サイズ"), ("none", "なし")];

pub(super) fn column_name(id: &str) -> &'static str {
    COLUMNS.iter().find(|c| c.0 == id).map_or("", |c| c.1)
}

pub(super) fn column_width(id: &str) -> f32 {
    COLUMNS.iter().find(|c| c.0 == id).map_or(0.0, |c| c.2)
}

/// Those that there are, each once.
fn known(v: &[String]) -> Vec<&'static str> {
    let mut out = vec![];
    for id in v.iter().filter_map(|c| COLUMNS.iter().map(|o| o.0).find(|o| o == c)) {
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// Every column in the user's order, and whether it is shown where a folder has no columns of its own.
pub(super) fn all_columns(l: &ListLook) -> Vec<(&'static str, bool)> {
    let mut order = known(&l.order);
    order.extend(COLUMNS.iter().map(|c| c.0).filter(|c| !order.contains(c)).collect::<Vec<_>>());
    let shown = if l.shown.is_empty() { COLUMNS[..USUAL].iter().map(|c| c.0).collect() } else { known(&l.shown) };
    order.into_iter().map(|c| (c, c == NAME || shown.contains(&c))).collect()
}

/// The columns of a list from left to right.
///
/// Lists written before columns could be moved are without the name. They were drawn in one fixed order, which they
/// keep; and one that has just what was shown at first then was no choice of the user's.
fn columns(p: &PanePref, l: &ListLook) -> Vec<&'static str> {
    let usual = || all_columns(l).into_iter().filter(|c| c.1).map(|c| c.0).collect();
    let Some(v) = &p.columns else { return usual() };
    let has = |id: &str| v.iter().any(|c| c == id);
    if !has(NAME) {
        if !has("added") && ["size", "time", "kind", "dims", "tags"].into_iter().all(has) {
            return usual();
        }
        return [NAME].into_iter().chain(["tags", "dims", "kind", "added", "time", "size"].into_iter().filter(|c| has(c))).collect();
    }
    known(v)
}

/// Takes `id` out and puts it before another one, or at the end.
fn put_before(v: &mut Vec<&'static str>, id: &'static str, before: Option<&str>) {
    if before == Some(id) {
        return;
    }
    v.retain(|c| *c != id);
    let at = before.and_then(|b| v.iter().position(|c| *c == b)).unwrap_or(v.len());
    v.insert(at, id);
}

fn fill(p: &mut PanePref, v: View) {
    let d = PanePref::default();
    (p.view, p.sets) = (v.view.unwrap_or(d.view), v.sets.unwrap_or(d.sets));
    p.tile_size = v.size.filter(|s| s.is_finite()).unwrap_or(d.tile_size).clamp(MIN_TILE, MAX_TILE);
    (p.sort, p.descending) = v.sort.unwrap_or((d.sort, d.descending));
    (p.columns, p.widths) = (v.columns, v.widths);
}

impl Main {
    /// The current pane has opened a folder.
    pub(super) fn recall(&mut self) {
        let v = self.folders.view(&self.tabs.cur().p.folder, |s| self.set.remember.has(s));
        fill(&mut self.tabs.cur_mut().p, v);
    }

    /// Before folders had views of their own, a pane took its view along: that one stands for all folders at first.
    pub(super) fn adopt_views(&mut self) {
        // The columns for all folders were kept in each project before; they are in the settings now.
        if let Some(v) = self.folders.common.columns.clone() {
            let all = columns(&PanePref { columns: Some(v), ..Default::default() }, &self.set.list);
            if self.set.list == ListLook::default() {
                self.keep_list(&all);
            }
            let _ = self.folders.edit(|f| f.common.columns.take().map(|_| ()));
        }
        let (p, d) = (self.tabs.cur().p.clone(), PanePref::default());
        if self.folders.common != View::default() || !self.folders.views.is_empty() || (p.view, p.tile_size, p.sort, p.descending) == (d.view, d.tile_size, d.sort, d.descending) {
            return;
        }
        let v = View { view: Some(p.view), size: Some(p.tile_size), sort: Some((p.sort, p.descending)), ..Default::default() };
        if let Err(e) = self.folders.edit(|f| f.set_view(None, v)) {
            self.error = Some(format!("{e:#}"));
        }
    }

    /// The user has changed how the current pane shows its folder.
    pub(super) fn keep_view(&mut self, what: Seen, cx: &mut Context<Self>) {
        let p = self.tabs.cur().p.clone();
        let own = self.set.remember.has(what);
        if what == Seen::Columns && !own {
            let v = self.columns_in(&p);
            self.set.list.widths = self.own_widths(&p);
            self.keep_list(&v);
            self.tabs.views().for_each(|v| (v.p.columns, v.p.widths) = Default::default());
            return self.save_set(cx);
        }
        let v = match what {
            Seen::View => View { view: Some(p.view), sets: Some(p.sets), ..Default::default() },
            Seen::Size => View { size: Some(p.tile_size), ..Default::default() },
            Seen::Sort => View { sort: Some((p.sort, p.descending)), ..Default::default() },
            Seen::Columns => View { columns: p.columns.clone(), widths: p.widths.clone(), ..Default::default() },
            Seen::Filters => return,
        };
        let r = self.folders.edit(|f| f.set_view(own.then_some(p.folder.as_str()), v));
        self.kept(r, cx);
        if !own {
            self.share_view(what, &p);
        }
    }

    /// The same for all folders: every pane follows at once.
    fn share_view(&mut self, what: Seen, p: &PanePref) {
        for v in self.tabs.views() {
            match what {
                Seen::View => (v.p.view, v.p.sets) = (p.view, p.sets),
                Seen::Size => v.p.tile_size = p.tile_size,
                Seen::Sort => (v.p.sort, v.p.descending) = (p.sort, p.descending),
                Seen::Columns | Seen::Filters => {}
            }
        }
        if what == Seen::Sort {
            self.relist();
        }
    }

    pub(super) fn set_view(&mut self, v: ViewMode, cx: &mut Context<Self>) {
        self.tabs.cur_mut().p.view = v;
        self.tabs.cur().to_top();
        self.keep_view(Seen::View, cx);
        cx.notify();
    }

    pub(super) fn keep_size(&mut self, cx: &mut Context<Self>) {
        self.keep_view(Seen::Size, cx);
    }

    pub(super) fn resize_tiles(&mut self, by: f32, cx: &mut Context<Self>) {
        let p = &mut self.tabs.cur_mut().p;
        if p.view == ViewMode::Tile {
            p.tile_size = (p.tile_size + by).clamp(MIN_TILE, MAX_TILE);
            self.keep_size(cx);
        }
        cx.notify();
    }

    pub(super) fn sort_now(&mut self, key: SortKey, down: bool, cx: &mut Context<Self>) {
        let p = &mut self.tabs.cur_mut().p;
        (p.sort, p.descending) = (key, down);
        self.keep_view(Seen::Sort, cx);
        self.refilter(cx);
    }

    /// The columns of a list from left to right.
    pub(super) fn columns_in(&self, p: &PanePref) -> Vec<&'static str> {
        columns(p, &self.set.list)
    }

    /// `shown` stands for all folders without columns of their own. The others keep their places behind what was before them.
    fn keep_list(&mut self, shown: &[&'static str]) {
        let mut order = shown.to_vec();
        let old: Vec<_> = all_columns(&self.set.list).into_iter().map(|c| c.0).collect();
        for (i, c) in old.iter().enumerate().filter(|(_, c)| !shown.contains(c)) {
            let at = old[..i].iter().rev().find_map(|b| order.iter().position(|o| o == b)).map_or(0, |i| i + 1);
            order.insert(at, c);
        }
        let own = |v: &[&str]| v.iter().map(|c| c.to_string()).collect();
        (self.set.list.order, self.set.list.shown) = (own(&order), own(shown));
    }

    /// From the settings: puts a column before the one that is at place `to` there, shown or not.
    pub(super) fn order_list(&mut self, id: &str, to: usize, cx: &mut Context<Self>) {
        let mut v = all_columns(&self.set.list);
        let Some(i) = v.iter().position(|c| c.0 == id) else { return };
        if loom_catalog::shift(&mut v, i, to).is_some() {
            self.slides.turn();
            self.write_list(v, cx);
        }
    }

    /// From the settings: shows a column or not, or takes it past its neighbour.
    pub(super) fn change_list(&mut self, id: &str, by: isize, cx: &mut Context<Self>) {
        let mut v = all_columns(&self.set.list);
        let Some(i) = v.iter().position(|c| c.0 == id) else { return };
        match i.checked_add_signed(by).filter(|t| *t < v.len()) {
            Some(to) if to != i => v.swap(i, to),
            Some(_) if id != NAME => v[i].1 ^= true,
            _ => return,
        }
        self.write_list(v, cx);
    }

    fn write_list(&mut self, v: Vec<(&'static str, bool)>, cx: &mut Context<Self>) {
        self.set.list.order = v.iter().map(|c| c.0.to_string()).collect();
        self.set.list.shown = v.iter().filter(|c| c.1).map(|c| c.0.to_string()).collect();
        self.save_set(cx);
        cx.notify();
    }

    pub(super) fn reset_list(&mut self, cx: &mut Context<Self>) {
        (self.set.list.order, self.set.list.shown, self.set.list.widths) = Default::default();
        self.save_set(cx);
        cx.notify();
    }

    pub(super) fn tile_line(&self) -> &'static str {
        TILE_LINES.iter().find(|x| x.0 == self.set.list.tile).unwrap_or(&TILE_LINES[0]).0
    }

    fn set_columns(&mut self, v: Vec<&str>, cx: &mut Context<Self>) {
        let widths = self.own_widths(&self.tabs.cur().p);
        self.tabs.cur_mut().p.widths = widths;
        self.tabs.cur_mut().p.columns = Some(v.into_iter().map(str::to_string).collect());
        self.keep_view(Seen::Columns, cx);
        cx.notify();
    }

    pub(super) fn turn_column(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut v = self.columns_in(&self.tabs.cur().p);
        let order: Vec<_> = all_columns(&self.set.list).into_iter().map(|c| c.0).collect();
        let Some(i) = order.iter().position(|o| *o == id && *o != NAME) else { return };
        if v.contains(&order[i]) {
            v.retain(|c| *c != order[i]);
        } else {
            // Behind those that come before it in the settings.
            let at = order[..i].iter().filter_map(|o| v.iter().position(|c| c == o)).max().map_or(0, |i| i + 1);
            v.insert(at, order[i]);
        }
        self.set_columns(v, cx);
    }

    /// The first columns in their first order, as wide as at first.
    pub(super) fn first_columns(&mut self, cx: &mut Context<Self>) {
        let p = &mut self.tabs.cur_mut().p;
        (p.columns, p.widths) = (Some(COLUMNS[..USUAL].iter().map(|c| c.0.to_string()).collect()), Default::default());
        self.edge = None;
        self.keep_view(Seen::Columns, cx);
        cx.notify();
    }

    /// Before another column, or behind the last one.
    pub(super) fn place_column(&mut self, id: &'static str, before: Option<&str>, cx: &mut Context<Self>) {
        let mut v = self.columns_in(&self.tabs.cur().p);
        put_before(&mut v, id, before);
        self.slides.turn();
        if v != self.columns_in(&self.tabs.cur().p) {
            self.set_columns(v, cx);
        }
    }

    /// Past its neighbour.
    pub(super) fn nudge_column(&mut self, id: &str, by: isize, cx: &mut Context<Self>) {
        let mut v = self.columns_in(&self.tabs.cur().p);
        let Some(i) = v.iter().position(|c| *c == id) else { return };
        if let Some(to) = i.checked_add_signed(by).filter(|t| *t < v.len()) {
            v.swap(i, to);
            self.slides.turn();
            self.set_columns(v, cx);
        }
    }

    /// Whether folders have it on their own, or all have the same.
    pub(super) fn turn_memory(&mut self, what: Seen, cx: &mut Context<Self>) {
        self.set.remember.flip(what);
        self.save_set(cx);
        if self.open.is_none() {
            return;
        }
        if what != Seen::Filters {
            if self.set.remember.has(what) {
                // Open panes go by their folders again.
                let (folders, remember) = (&self.folders, &self.set.remember);
                for v in self.tabs.views() {
                    let mut p = v.p.clone();
                    fill(&mut p, folders.view(&v.p.folder, |s| remember.has(s)));
                    match what {
                        Seen::View => (v.p.view, v.p.sets) = (p.view, p.sets),
                        Seen::Size => v.p.tile_size = p.tile_size,
                        Seen::Sort => (v.p.sort, v.p.descending) = (p.sort, p.descending),
                        _ => (v.p.columns, v.p.widths) = (p.columns, p.widths),
                    }
                }
            } else {
                // What is seen now becomes the one for all. The folders keep theirs for later.
                self.keep_view(what, cx);
            }
        }
        self.relist();
        cx.notify();
    }

    pub(super) fn forget_view(&mut self, what: Seen, cx: &mut Context<Self>) {
        let dir = self.tabs.cur().p.folder.clone();
        let r = self.folders.edit(|f| f.drop_view(&dir, what));
        self.kept(r, cx);
        let v = self.folders.view(&dir, |s| self.set.remember.has(s));
        let mut p = self.tabs.cur().p.clone();
        fill(&mut p, v);
        let now = &mut self.tabs.cur_mut().p;
        match what {
            Seen::View => (now.view, now.sets) = (p.view, p.sets),
            Seen::Size => now.tile_size = p.tile_size,
            Seen::Sort => (now.sort, now.descending) = (p.sort, p.descending),
            Seen::Columns => (now.columns, now.widths) = (p.columns, p.widths),
            Seen::Filters => {}
        }
        self.relist();
        cx.notify();
    }

    /// The filters that a folder offers and the folder that says so; none for all of them.
    pub(super) fn shown_in(&self, folder: &str) -> Option<(&str, &[String])> {
        if self.set.remember.filters { self.folders.shown(folder) } else { self.folders.common_filters.as_deref().map(|v| (EVERYWHERE, v)) }
    }
}

/// In place of a folder, for what holds for all of them.
pub(super) const EVERYWHERE: &str = "*";

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn of(v: Option<&str>) -> String {
        columns(&PanePref { columns: v.map(|v| v.split(' ').map(str::to_string).collect()), ..Default::default() }, &ListLook::default()).join(" ")
    }

    #[test]
    fn columns_from_the_settings() {
        let own = |v: &str| v.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        let l = ListLook { order: own("size name later size path"), shown: own("path size"), ..Default::default() };
        assert_eq!(columns(&PanePref::default(), &l).join(" "), "size name path");
        // New ones come last and are not shown.
        assert_eq!(all_columns(&l).iter().map(|c| c.0).collect::<Vec<_>>().join(" "), "size name path time kind tags dims tris added");
        assert_eq!(all_columns(&ListLook::default()).iter().filter(|c| c.1).count(), USUAL);
    }

    #[test]
    fn columns_of_old_and_new_settings() {
        let usual = "name time size kind";
        assert_eq!(of(None), usual);
        // What the version before wrote: all of the first ones are no choice, anything else is, and looks as it did.
        assert_eq!(of(Some("size time kind dims tags")), usual);
        assert_eq!(of(Some("size time kind dims tags added")), "name tags dims kind added time size");
        assert_eq!(of(Some("size tags")), "name tags size");
        assert_eq!(of(Some("")), "name");
        // Any order; what is unknown or there twice is left out.
        assert_eq!(of(Some("size name tags dims kind time")), "size name tags dims kind time");
        assert_eq!(of(Some("size later size name")), "size name");
    }

    #[test]
    fn putting_a_column_somewhere_else() {
        let to = |id, before| {
            let mut v = vec!["name", "time", "size"];
            put_before(&mut v, id, before);
            v.join(" ")
        };
        assert_eq!((to("size", Some("name")), to("name", None), to("time", Some("time")), to("name", Some("size"))), ("size name time".into(), "time size name".into(), "name time size".into(), "time name size".into()));
    }
}
