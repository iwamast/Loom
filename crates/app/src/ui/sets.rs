//! The pictures of one texture as one item: which they are, unfolding them, and what is said about them.
//!
//! Such an item has a path that no file can have. `Main::selection` puts the pictures in its place, so that whatever is
//! done to it is done to all of them.
use super::*;
use loom_catalog::{EndRow, SortKey};
use std::collections::BTreeMap;
use std::time::Instant;

/// From one picture of a pile to the next.
const SHIFT: f32 = 6.0;

/// Ends the path of a set. It sorts before everything that can be in a name.
pub(super) const MARK: char = '\u{1}';

pub(super) fn is_set(rel: &str) -> bool {
    rel.ends_with(MARK)
}

pub(super) struct Member {
    pub rel: String,
    /// Its line in the table.
    pub row: Option<u16>,
    /// How much of its name it has in common with the others.
    pub cut: usize,
}

pub(super) struct Set {
    /// What the names of its pictures begin with.
    pub name: String,
    /// It as an item: all sizes together, the newest time, and the rest from the picture in front.
    pub entry: Entry,
    pub parts: Vec<Member>,
    /// Those that are drawn one behind the other.
    pub pile: Vec<usize>,
    /// How many of them the search or the filter has found.
    pub hits: usize,
}

impl Set {
    pub fn front(&self) -> &str {
        &self.parts[self.pile[0]].rel
    }

    pub fn rels(&self) -> impl Iterator<Item = &String> {
        self.parts.iter().map(|p| &p.rel)
    }
}

/// The sets of a pane.
#[derive(Default)]
pub(super) struct Sets {
    pub all: HashMap<String, Set>,
    /// Those that are unfolded.
    pub open: BTreeSet<String>,
    /// The pictures in the list because their set is unfolded: the set, and the place in it.
    pub inner: HashMap<String, (String, usize)>,
    /// Sets that were just unfolded: since when, and how much of their pictures could be seen then.
    came: HashMap<String, (Instant, f32)>,
    /// Pictures on their way back into their set.
    gone: Vec<Gone>,
    /// Everything behind this place in the list goes elsewhere since then, by so many places.
    shift: Option<(Instant, usize, isize)>,
}

struct Gone {
    rel: String,
    id: String,
    role: String,
    at: Bounds<Pixels>,
    since: Instant,
    full: f32,
}

impl Gone {
    /// Seen from where it goes to, and how much of it can be seen.
    fn now(&self, to: Point<Pixels>) -> (Point<Pixels>, f32) {
        let k = slides::left(self.since.elapsed());
        (to + (self.at.origin - to) * k, self.full * k)
    }
}

/// By which an item of a pane is known while it glides.
pub(super) fn item_key(pane: usize, rel: &str) -> String {
    format!("item {pane} {rel}")
}

impl Sets {
    /// Forgets what has arrived. Whether something is still on its way.
    fn moving(&mut self) -> bool {
        self.came.retain(|_, c| c.0.elapsed() < slides::TIME);
        self.gone.retain(|g| g.since.elapsed() < slides::TIME);
        self.shift.take_if(|x| x.0.elapsed() >= slides::TIME);
        !self.came.is_empty() || !self.gone.is_empty() || self.shift.is_some()
    }

    /// How much can be seen of the pictures of a set.
    pub fn part_light(&self, id: &str) -> f32 {
        self.came.get(id).map_or(1.0, |(t, from)| 1.0 - (1.0 - from) * slides::left(t.elapsed()))
    }

    /// The same for the ground behind it. It does not glide, as it may be in several rows: it goes, and comes elsewhere.
    pub fn ground_light(&self, id: &str, at: usize) -> f32 {
        let shift = self.shift.filter(|x| at > x.1).map_or(1.0, |x| 1.0 - slides::left(x.0.elapsed()));
        shift.min(self.part_light(id))
    }

    /// Since when something is at place `i`, and where it was before, if that is not long ago.
    pub fn before(&self, i: usize) -> Option<(Instant, usize)> {
        let (t, at, by) = self.shift?;
        Some((t, i.checked_add_signed(-by).filter(|old| i > at && *old > at)?))
    }

    /// Files have other paths now: sets stay unfolded under their new names.
    pub fn follow(&mut self, place: impl Fn(&mut String)) {
        let new = |id: &String| {
            let (old, base) = (self.all.get(id)?.front(), id.trim_end_matches(MARK));
            let mut now = old.to_string();
            place(&mut now);
            (now != old).then(|| now.strip_suffix(old.strip_prefix(base)?).map(|b| format!("{b}{MARK}")))?
        };
        let more: Vec<String> = self.open.iter().filter_map(new).collect();
        // Those that are not there are dropped with the next list.
        self.open.extend(more);
    }
}

impl work::View {
    /// The files that an item stands for.
    pub fn rels_of(&self, id: &str) -> Vec<String> {
        self.sets.all.get(id).map_or_else(|| vec![id.to_string()], |x| x.rels().cloned().collect())
    }

    /// The files that are selected, with all of every set.
    pub fn chosen(&self) -> Vec<String> {
        if !self.selected.iter().any(|r| is_set(r)) {
            return self.selected.iter().cloned().collect();
        }
        self.selected.iter().flat_map(|r| self.rels_of(r)).collect::<BTreeSet<_>>().into_iter().collect()
    }

    /// The set that is all of the selection.
    pub fn lone_set(&self) -> Option<&Set> {
        self.selected.first().filter(|_| self.selected.len() == 1).and_then(|id| self.sets.all.get(id))
    }

    pub fn set_with(&self, rel: &str) -> Option<&str> {
        self.sets.inner.get(rel).map(|i| i.0.as_str()).or_else(|| self.sets.all.iter().find(|(_, x)| x.rels().any(|r| r == rel)).map(|(id, _)| id.as_str()))
    }

    /// Items, where the pictures of an unfolded set do not count for themselves.
    pub fn count(&self) -> usize {
        self.items.len() - self.sets.inner.len()
    }

    /// The set at a place in the list, or the one whose picture is there, if it is unfolded.
    pub fn open_at(&self, i: usize) -> Option<&str> {
        let rel = self.items.get(i)?;
        self.sets.inner.get(rel).map(|x| x.0.as_str()).or_else(|| self.sets.open.get(rel).map(String::as_str))
    }

    /// `（1 セット・8 枚を選択）`
    pub fn selection_text(&self) -> String {
        let n = |n: usize| listing::thousands(n as u64);
        let sets: Vec<&Set> = self.selected.iter().filter_map(|r| self.sets.all.get(r)).collect();
        if sets.is_empty() {
            return listing::fill(words::CHOSEN, &[&n(self.selected.len())]);
        }
        let pictures = sets.iter().map(|x| x.parts.len()).sum::<usize>();
        // Those of a set that is selected itself are in its number.
        let rest = self.selected.iter().filter(|r| !is_set(r) && self.sets.inner.get(*r).is_none_or(|i| !self.selected.contains(&i.0))).count();
        if rest == 0 { listing::fill(words::CHOSEN_SETS, &[&n(sets.len()), &n(pictures)]) } else { listing::fill(words::CHOSEN_BOTH, &[&n(sets.len()), &n(pictures), &n(rest)]) }
    }
}

impl Main {
    /// The table of the project that is open.
    pub(super) fn take_ends(&mut self) {
        let own = self.open.as_ref().and_then(|o| o.project.shared.texture_ends.clone());
        self.ends = own.map_or_else(Default::default, loom_catalog::Ends::new);
        if let Some(o) = &self.open {
            o.engine.ends(self.ends.clone());
        }
    }

    /// Puts files in order, with sets in place of their pictures. `whole`: what there was before the search or the filter,
    /// where one picture is enough for all of its set. `kept`: they are in order already.
    pub(super) fn gather(&self, seen: Vec<&Entry>, whole: Option<Vec<&Entry>>, sort: Option<(SortKey, bool)>) -> (Vec<String>, HashMap<String, Set>) {
        let t = std::time::Instant::now();
        let found: Option<HashSet<*const Entry>> = whole.is_some().then(|| seen.iter().map(|e| *e as *const _).collect());
        let all = match whole {
            Some(mut w) => {
                // Only folders where something was found.
                let dirs: HashSet<&str> = seen.iter().filter(|e| e.kind == Kind::Image).map(|e| e.parent()).collect();
                w.retain(|e| e.kind == Kind::Image && dirs.contains(e.parent()));
                w
            }
            None => seen.clone(),
        };
        let mut sets: HashMap<String, Set> = HashMap::new();
        let mut of: HashMap<*const Entry, String> = HashMap::new();
        for v in self.ends.sets(&all) {
            let hits = found.as_ref().map_or(v.len(), |f| v.iter().filter(|p| f.contains(&(all[p.at] as *const _))).count());
            if hits == 0 {
                continue;
            }
            let pile = self.ends.pile(v.iter().map(|p| p.row));
            let front = all[v[pile[0]].at];
            let base = &front.rel[..v[pile[0]].common];
            let id = format!("{base}{MARK}");
            let mut entry = Entry { rel: id.clone(), size: 0, ..front.clone() };
            for e in v.iter().map(|p| all[p.at]) {
                of.insert(e as *const _, id.clone());
                entry.size += e.size;
                (entry.mtime, entry.added, entry.online) = (entry.mtime.max(e.mtime), entry.added.max(e.added), entry.online || e.online);
            }
            let parts = v.iter().map(|p| Member { rel: all[p.at].rel.clone(), row: p.row, cut: p.common + all[p.at].name().len() - all[p.at].rel.len() }).collect();
            sets.insert(id, Set { name: base.rsplit('/').next().unwrap_or(base).into(), entry, parts, pile, hits });
        }
        let items = match sort {
            Some((key, down)) => {
                let mixed = seen.into_iter().filter(|e| !of.contains_key(&(*e as *const _))).chain(sets.values().map(|x| &x.entry)).collect();
                filter::order(mixed, key, down)
            }
            None => {
                let mut had = HashSet::new();
                seen.into_iter().filter_map(|e| match of.get(&(e as *const _)) {
                    Some(id) => had.insert(id).then(|| id.clone()),
                    None => Some(e.rel.clone()),
                }).collect()
            }
        };
        log(|| format!("{} sets in {} files in {:.1} ms", sets.len(), all.len(), t.elapsed().as_secs_f64() * 1e3));
        (items, sets)
    }

    /// Puts the pictures of unfolded sets behind them.
    pub(super) fn unfold(items: Vec<String>, sets: &mut Sets) -> Vec<String> {
        sets.inner.clear();
        sets.open.retain(|id| sets.all.contains_key(id));
        if sets.open.is_empty() {
            return items;
        }
        let mut out = Vec::with_capacity(items.len() + 8 * sets.open.len());
        for id in items {
            let set = sets.open.get(&id).and_then(|id| sets.all.get(id));
            out.push(id.clone());
            for (n, r) in set.iter().flat_map(|x| x.rels().enumerate()) {
                sets.inner.insert(r.clone(), (id.clone(), n));
                out.push(r.clone());
            }
        }
        out
    }

    /// Unfolds a set of pane `p`, or folds it.
    pub(super) fn turn_set(&mut self, p: usize, id: &str, cx: &mut Context<Self>) {
        self.send_off(p, id);
        let v = self.tabs.pane_mut(p);
        if !v.sets.open.remove(id) {
            v.sets.open.insert(id.to_string());
        } else if v.sets.inner.iter().any(|(r, x)| x.0 == id && v.selected.contains(r)) {
            // What was selected in it cannot be seen any more: the set is what is left of it on screen.
            let inner = std::mem::take(&mut v.sets.inner);
            v.selected.retain(|r| inner.get(r).is_none_or(|x| x.0 != id));
            v.selected.insert(id.to_string());
            v.sets.inner = inner;
        }
        if v.anchor.as_ref().is_some_and(|a| v.sets.inner.get(a).is_some_and(|x| x.0 == id)) {
            v.anchor = Some(id.to_string());
        }
        self.list_pane(p);
        cx.notify();
    }

    /// Before a set is unfolded or folded: its pictures come out of it, or go back, and the others make room.
    fn send_off(&mut self, p: usize, id: &str) {
        if !self.slides.on() {
            return;
        }
        let (now, slides, ends) = (Instant::now(), self.slides.clone(), &self.ends);
        let v = &mut self.tabs.tab_mut().panes[p];
        let (pane, sets) = (v.id, &mut v.sets);
        let Some(x) = sets.all.get(id) else { return };
        let n = x.parts.len() as isize;
        let by = if sets.open.contains(id) { -n } else { n };
        let own = slides.seen(&item_key(pane, id)).map(|b| b.origin);
        if sets.open.contains(id) {
            let full = sets.part_light(id);
            let gone = x.parts.iter().filter_map(|m| Some(Gone { at: slides.seen(&item_key(pane, &m.rel))?, rel: m.rel.clone(), id: id.into(), role: ends.role(m.row), since: now, full }));
            sets.gone.extend(gone);
            sets.came.remove(id);
        } else {
            let mut from = 0.0;
            for r in x.rels() {
                // Maybe it is still on its way back.
                let back = sets.gone.iter().find(|g| g.rel == *r).map(|g| g.now(own.unwrap_or(g.at.origin)));
                from = back.map_or(from, |b| b.1);
                if let Some(at) = back.map(|b| b.0).or(own) {
                    slides.throw(&item_key(pane, r), at);
                }
            }
            sets.gone.retain(|g| g.id != id);
            sets.came.insert(id.into(), (now, from));
        }
        let at = v.items.iter().position(|i| i == id).unwrap_or(0);
        sets.shift = Some((now, at, by));
        slides.turn();
    }

    /// Whether drawings are needed for things on their way in this pane.
    pub(super) fn sets_moving(&mut self, p: usize) -> bool {
        self.tabs.pane_mut(p).sets.moving()
    }

    /// Pictures on their way back into their sets, over the list: each with its role, place and light.
    pub(super) fn going_back(&self, p: usize) -> Vec<(Entry, String, Bounds<Pixels>, f32)> {
        let v = self.tabs.pane(p);
        v.sets.gone.iter().filter_map(|g| {
            let to = self.slides.place(&item_key(v.id, &g.id)).map_or(g.at.origin, |b| b.origin);
            let (at, light) = g.now(to);
            Some((self.entry(&g.rel)?.clone(), g.role.clone(), Bounds::new(point(at.x.round(), at.y.round()), g.at.size), light))
        }).collect()
    }

    /// From the keyboard and the menu: all sets of the selection. A picture of an unfolded one stands for it.
    pub(super) fn turn_sets_chosen(&mut self, cx: &mut Context<Self>) {
        let v = self.tabs.cur();
        let ids: BTreeSet<String> = v.selected.iter().filter_map(|r| if is_set(r) { Some(r.clone()) } else { v.sets.inner.get(r).map(|x| x.0.clone()) }).collect();
        if ids.is_empty() {
            self.note = Some(words::NO_SET_CHOSEN.into());
            return cx.notify();
        }
        // Some are folded: then all of them get unfolded.
        let close = ids.iter().all(|i| v.sets.open.contains(i));
        let ids: Vec<String> = ids.into_iter().filter(|i| close || !v.sets.open.contains(i)).collect();
        let at = self.tabs.tab().at;
        ids.iter().for_each(|i| self.turn_set(at, i, cx));
    }

    /// Whether the menu is about a set, or a picture of an unfolded one; and whether that is unfolded.
    pub(super) fn set_in_menu(&self) -> Option<bool> {
        let v = self.tabs.cur();
        let one = v.selected.first().filter(|_| v.selected.len() == 1)?;
        (v.sets.all.contains_key(one) || v.sets.inner.contains_key(one)).then(|| v.sets.inner.contains_key(one) || v.sets.open.contains(one))
    }

    /// Sets, or every picture by itself.
    pub(super) fn turn_sets(&mut self, cx: &mut Context<Self>) {
        let v = self.tabs.cur_mut();
        let (on, chosen) = (!v.p.sets, v.chosen());
        let anchor = v.anchor.take().map(|a| v.sets.all.get(&a).map_or(a, |x| x.front().to_string()));
        v.p.sets = on;
        self.keep_view(loom_catalog::Seen::View, cx);
        // They are listed again before what they stand for now can be told.
        self.tabs.cur_mut().selected.clear();
        self.relist();
        let v = self.tabs.cur_mut();
        v.selected = v.find(&chosen.into_iter().collect()).0;
        v.anchor = anchor.map(|a| v.set_with(&a).map(str::to_string).unwrap_or(a)).filter(|a| v.items.contains(a));
        cx.notify();
    }

    /// The entry of a file, and for a set that of the picture in front.
    pub(super) fn front_of(&self, rel: &str) -> Option<&Entry> {
        if is_set(rel) { self.set(rel).and_then(|x| self.entry(x.front())) } else { self.entry(rel) }
    }

    /// In the tab on screen.
    pub(super) fn set(&self, id: &str) -> Option<&Set> {
        let t = self.tabs.tab();
        std::iter::once(&t.panes[t.at]).chain(&t.panes).find_map(|v| v.sets.all.get(id))
    }

    /// What it is called on screen.
    pub(super) fn shown_name<'a>(&'a self, e: &'a Entry) -> &'a str {
        e.name().trim_end_matches(MARK)
    }

    /// The line of the table for a picture.
    pub(super) fn end_row(&self, e: &Entry) -> Option<&EndRow> {
        (e.kind == Kind::Image && !is_set(&e.rel)).then(|| self.ends.row_of(e.name())).flatten()
    }

    /// `R` and what is in there, for each channel of a picture with several things in it.
    pub(super) fn channels(row: &EndRow) -> Vec<(&'static str, String)> {
        row.contents().into_iter().map(|(c, h, inverted)| (c, if inverted { listing::fill(words::INVERTED, &[&h.name()]) } else { h.name().into() })).collect()
    }

    /// Tags of a file, or all that the pictures of a set have.
    pub(super) fn tags_of(&self, e: &Entry) -> Vec<&str> {
        match self.set(&e.rel).filter(|_| is_set(&e.rel)) {
            Some(x) => x.rels().flat_map(|r| self.marks.tags(r)).map(|t| (t, ())).collect::<BTreeMap<_, _>>().into_keys().collect(),
            None => self.marks.tags(&e.rel).collect(),
        }
    }

    /// Whether it is a favourite: of a set all of it.
    pub(super) fn starred(&self, rel: &str) -> bool {
        if is_set(rel) { self.set(rel).is_some_and(|x| x.rels().all(|r| self.marks.is_favorite(r))) } else { self.marks.is_favorite(rel) }
    }

    /// Whether it waits to be moved.
    pub(super) fn is_going(&self, rel: &str) -> bool {
        if is_set(rel) { self.set(rel).is_some_and(|x| x.rels().all(|r| self.is_cut(r))) } else { self.is_cut(rel) }
    }

    /// Before a file is shown in its folder: a set that it is in gets unfolded.
    pub(super) fn show_part(&mut self, rel: &str) {
        let at = self.tabs.tab().at;
        let v = self.tabs.pane_mut(at);
        if !v.items.iter().any(|i| i == rel) {
            if let Some(id) = v.set_with(rel).map(str::to_string) {
                v.sets.open.insert(id);
                self.list_pane(at);
            }
        }
    }

    /// The button at the corner of a set: how many pictures there are, and it shows them.
    pub(super) fn set_button(&self, p: usize, id: &str, x: &Set, cx: &mut Context<Self>) -> Stateful<Div> {
        let (t, on, id) = (th(), self.tabs.pane(p).sets.open.contains(id), id.to_string());
        let what = self.set.keys.hint(if on { words::FOLD } else { words::UNFOLD }, "fold-set");
        let help = if x.hits < x.parts.len() { format!("{what}\n{}", listing::fill(words::PARTLY, &[&x.hits, &x.parts.len()])) } else { what };
        div().id("set").debug_selector(|| "set".into()).absolute().bottom(s(4.0)).right(s(4.0)).h(s(24.0)).px(s(6.0)).flex().items_center().gap(s(4.0)).rounded(s(t.r_button)).border_1().cursor_pointer()
            .bg(rgb(if on { t.selected } else { t.raised })).border_color(rgb(if on { t.accent } else { t.raised_edge })).group(LIT).hover(|x| x.bg(rgb(if on { t.selected } else { t.hover })))
            .text_size(s(t.size_small)).text_color(rgb(if on { t.strong } else { t.item })).tooltip(frame::tip(help))
            .child(icon("layers", 13.0, if on { t.strong } else { t.item })).child(x.parts.len().to_string())
            // It is not a click on the tile.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |m, _, _, cx| m.turn_set(p, &id, cx)))
    }

    /// Up to three pictures, each a little further back, up and to the right.
    pub(super) fn pile(&mut self, x: &[Entry], side: f32, scale: f32) -> Div {
        let t = th();
        let back = SHIFT * (x.len() - 1) as f32;
        let each = side - back;
        let mut d = div().size_full().relative();
        for (n, e) in x.iter().enumerate().rev() {
            let at = SHIFT * n as f32;
            let p = self.picture(e, f32::from(s(each)), scale);
            d = d.child(div().absolute().left(s(at)).top(s(back - at)).size(s(each)).bg(rgb(t.thumb)).border_1().border_color(rgb(t.edge)).child(p));
        }
        d
    }

    /// The pictures that lie on top of a set, the first one in front.
    pub(super) fn top_of(&self, x: &Set) -> Vec<Entry> {
        x.pile.iter().filter_map(|n| self.entry(&x.parts[*n].rel)).cloned().collect()
    }

    /// What a picture is in its unfolded set.
    pub(super) fn role_in(&self, v: &work::View, rel: &str) -> Option<String> {
        let (id, n) = v.sets.inner.get(rel)?;
        Some(self.ends.role(v.sets.all.get(id)?.parts[*n].row))
    }
}

impl work::View {
    /// The items that stand for these files: a set for all of its pictures, and a picture where it is alone. And whether
    /// that is all of them.
    pub fn find(&self, rels: &HashSet<String>) -> (BTreeSet<String>, bool) {
        let mut left: HashSet<&String> = rels.iter().collect();
        let found = self.items.iter().filter(|i| match self.sets.all.get(*i) {
            Some(x) => {
                let all = x.rels().all(|r| rels.contains(r));
                if all {
                    left.retain(|r| x.rels().all(|o| o != *r));
                }
                all
            }
            // Its set may be found already.
            None => left.remove(*i),
        }).cloned().collect();
        (found, left.is_empty())
    }

    /// Unfolds sets of which only some are among these. Whether there were any that were not.
    pub fn unfold_for(&mut self, rels: &HashSet<String>, sure: bool) -> bool {
        let part = |x: &Set| x.rels().any(|r| rels.contains(r)) && !x.rels().all(|r| rels.contains(r));
        let ids: Vec<String> = self.sets.all.iter().filter(|(id, x)| sure && !self.sets.open.contains(*id) && part(x)).map(|x| x.0.clone()).collect();
        let any = !ids.is_empty();
        self.sets.open.extend(ids);
        any
    }
}
