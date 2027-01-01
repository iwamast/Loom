//! The shelf in up to three parts side by side. Each shows some of the saved shelves; a shelf can be in several of them.
//!
//! What is on the shelves is in `shelves.json`, and only there. Which of them are open where is in `view.json`:
//! closing, moving and splitting never touch what is on a shelf.
use super::dialog::Dialog;
use super::frame::Drag;
use super::places::TO_SHELF;
use super::sidebar::SideRow;
use super::*;
use loom_catalog::{ShelfPane, shift};

/// At most so many parts, none narrower than this, with this between them.
pub(super) const PARTS: usize = 3;
const LEAST: f32 = 180.0;
pub(super) const EDGE: f32 = 8.0;
/// How far an arrow key moves an edge.
const STEP: f32 = 16.0;

/// Widths of the parts. Where there is no room for the least ones they are all alike; the shares stay as they are.
pub(super) fn widths(total: f32, shares: &[f32]) -> Vec<f32> {
    let n = shares.len().max(1);
    let room = (total - EDGE * (n - 1) as f32).max(0.0);
    let least = LEAST.min(room / n as f32);
    let sum: f32 = shares.iter().sum();
    let mut out: Vec<f32> = shares.iter().map(|x| x / sum * room).collect();
    // Those that are too narrow get the least; the others share what is left in the same proportions.
    loop {
        let (small, large): (Vec<_>, Vec<_>) = (0..out.len()).partition(|i| out[*i] <= least + 0.01);
        let left = room - least * small.len() as f32;
        let sum: f32 = large.iter().map(|i| shares[*i]).sum();
        small.iter().for_each(|i| out[*i] = least);
        large.iter().for_each(|i| out[*i] = shares[*i] / sum * left);
        if large.iter().all(|i| out[*i] >= least - 0.01) {
            return out;
        }
    }
}

/// A place of the shelf to drop things on.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Spot {
    Part(usize),
    Tab(usize, u64),
}

impl Spot {
    pub fn zone(self) -> String {
        match self {
            Spot::Part(p) => format!("{TO_SHELF}/{p}"),
            Spot::Tab(p, t) => format!("{TO_SHELF}/{p}/{t}"),
        }
    }

    pub fn of(zone: &str) -> Option<Self> {
        let mut v = zone.strip_prefix(TO_SHELF)?.strip_prefix('/')?.split('/');
        let p = v.next()?.parse().ok()?;
        Some(v.next().and_then(|t| t.parse().ok()).map_or(Spot::Part(p), |t| Spot::Tab(p, t)))
    }
}

impl Main {
    /// After a project was opened. Before the shelf could be split, every tab was on screen: so all are open at first.
    pub(super) fn load_splits(&mut self) {
        if self.prefs.shelves.is_empty() {
            self.prefs.shelves = vec![ShelfPane { share: 1.0, open: self.shelves.tabs.iter().map(|t| t.id).collect(), at: self.prefs.shelf }];
        }
        self.prefs.shelves.truncate(PARTS);
        for p in &mut self.prefs.shelves {
            if !p.share.is_finite() || p.share <= 0.0 {
                p.share = 1.0;
            }
        }
        self.tidy_splits();
    }

    /// Forgets shelves that are no more, before their numbers are given to others.
    pub(super) fn tidy_splits(&mut self) {
        if self.prefs.shelves.is_empty() {
            self.prefs.shelves.push(ShelfPane { share: 1.0, ..Default::default() });
        }
        let known: Vec<u64> = self.shelves.tabs.iter().map(|t| t.id).collect();
        for p in &mut self.prefs.shelves {
            // Nothing at all: more likely the file could not be read.
            if !known.is_empty() {
                p.open.retain(|i| known.contains(i));
            }
            if !p.open.contains(&p.at) {
                p.at = p.open.first().copied().unwrap_or(0);
            }
        }
        self.prefs.shelf_part = self.prefs.shelf_part.min(self.prefs.shelves.len() - 1);
        self.prefs.shelf = self.prefs.shelves[self.prefs.shelf_part].at;
    }

    /// The part that was used last.
    pub(super) fn part(&self) -> usize {
        self.prefs.shelf_part.min(self.prefs.shelves.len().saturating_sub(1))
    }

    pub(super) fn parts(&self) -> usize {
        self.prefs.shelves.len()
    }

    pub(super) fn use_part(&mut self, p: usize) {
        if p < self.parts() {
            self.prefs.shelf_part = p;
        }
    }

    /// The shelf that a part shows.
    pub(super) fn shown_shelf(&self, p: usize) -> Option<u64> {
        let v = self.prefs.shelves.get(p)?;
        let there = |i: &u64| self.shelves.tab(*i).is_some();
        Some(v.at).filter(|i| v.open.contains(i) && there(i)).or_else(|| v.open.iter().copied().find(there))
    }

    /// Those of a part that are there.
    pub(super) fn open_shelves(&self, p: usize) -> Vec<u64> {
        self.prefs.shelves.get(p).map_or(vec![], |v| v.open.iter().copied().filter(|i| self.shelves.tab(*i).is_some()).collect())
    }

    /// Where something goes that is added without saying where: to what the part used last shows, else to what another
    /// one shows, else to the first saved shelf. None if there is no shelf at all.
    pub(super) fn shelf_for_new(&self) -> Option<u64> {
        self.shown_shelf(self.part()).or_else(|| (0..self.parts()).find_map(|p| self.shown_shelf(p))).or(self.shelves.tabs.first().map(|t| t.id))
    }

    /// Brings a shelf to the front: where it is open, or else in the part used last.
    pub(super) fn show_shelf(&mut self, tab: u64) {
        let own = self.part();
        let has = |p: &usize| self.prefs.shelves[*p].open.contains(&tab);
        let p = Some(own).filter(has).or_else(|| (0..self.parts()).find(has)).unwrap_or(own);
        self.open_in(p, tab);
    }

    /// In this part, whether it was open there or not.
    pub(super) fn open_in(&mut self, p: usize, tab: u64) {
        let before = self.shown_at(p);
        let v = &mut self.prefs.shelves[p];
        if !v.open.contains(&tab) {
            v.open.push(tab);
        }
        v.at = tab;
        self.unfold_shelf();
        self.prefs.shelf_part = p;
        self.tidy_splits();
        if let Some(i) = self.open_shelves(p).iter().position(|t| *t == tab) {
            self.shelf.tab_scroll[p].scroll_to_item(i);
        }
        self.shelf_came(p, before);
    }

    /// Which of its open shelves a part shows, and its place among them.
    fn shown_at(&self, p: usize) -> Option<(u64, usize)> {
        let t = self.shown_shelf(p)?;
        Some((t, self.open_shelves(p).iter().position(|x| *x == t)?))
    }

    /// Another shelf comes in from the side where its tab is.
    fn shelf_came(&mut self, p: usize, before: Option<(u64, usize)>) {
        let now = self.shown_at(p);
        if now.map(|n| n.0) != before.map(|b| b.0) {
            let right = now.zip(before).is_none_or(|(n, b)| n.1 >= b.1);
            self.shelf.came[p] = Some((std::time::Instant::now(), if right { 1.0 } else { -1.0 }));
            self.slides.turn();
        }
    }

    /// It stays among the saved ones.
    pub(super) fn close_shelf(&mut self, p: usize, tab: u64, cx: &mut Context<Self>) {
        let v = &mut self.prefs.shelves[p];
        let Some(i) = v.open.iter().position(|t| *t == tab) else { return };
        let before = self.shown_at(p);
        self.slides.turn();
        let v = &mut self.prefs.shelves[p];
        v.open.remove(i);
        if v.at == tab {
            v.at = v.open.get(i).or(v.open.last()).copied().unwrap_or(0);
        }
        let next = v.at;
        if self.shelf.at.as_ref().is_some_and(|r| matches!(r, SideRow::ShelfTab(t) | SideRow::ShelfItem(t, _) if *t == tab)) && self.part() == p {
            self.shelf.at = Some(SideRow::ShelfTab(next));
        }
        self.tidy_splits();
        self.shelf_came(p, before);
        cx.notify();
    }

    /// From the list of saved shelves.
    pub(super) fn turn_shelf(&mut self, tab: u64, cx: &mut Context<Self>) {
        let p = self.part();
        if self.prefs.shelves[p].open.contains(&tab) { self.close_shelf(p, tab, cx) } else { self.open_in(p, tab) }
        cx.notify();
    }

    pub(super) fn split_shelf(&mut self, cx: &mut Context<Self>) {
        let p = self.part();
        if self.parts() >= PARTS {
            return;
        }
        let shown = self.shown_shelf(p).filter(|_| self.open_shelves(p).len() > 1);
        let share = self.prefs.shelves[p].share / 2.0;
        self.prefs.shelves[p].share = share;
        self.prefs.shelves.insert(p + 1, ShelfPane { share, ..Default::default() });
        self.unfold_shelf();
        self.shelf.reset_scroll();
        match shown {
            Some(tab) => self.move_shelf_to(p, tab, p + 1, usize::MAX, cx),
            None => {
                self.prefs.shelf_part = p + 1;
                self.shelf.at = None;
            }
        }
        self.tidy_splits();
        cx.notify();
    }

    /// Its shelves stay among the saved ones.
    pub(super) fn unsplit_shelf(&mut self, cx: &mut Context<Self>) {
        let p = self.part();
        if self.parts() < 2 {
            return;
        }
        let gone = self.prefs.shelves.remove(p);
        let to = p.saturating_sub(1);
        self.prefs.shelves[to].share += gone.share;
        self.prefs.shelf_part = to;
        self.shelf.at = None;
        self.shelf.reset_scroll();
        self.tidy_splits();
        self.note = Some("分割を閉じました。開いていたシェルフは保存されています（＋ から開けます）".into());
        cx.notify();
    }

    /// Takes an open shelf to another part. Where it is open there already, that one comes to the front.
    pub(super) fn move_shelf_to(&mut self, from: usize, tab: u64, to: usize, at: usize, cx: &mut Context<Self>) {
        if from == to || to >= self.parts() || !self.prefs.shelves[from].open.contains(&tab) {
            return;
        }
        self.close_shelf(from, tab, cx);
        let v = &mut self.prefs.shelves[to];
        if !v.open.contains(&tab) {
            v.open.insert(at.min(v.open.len()), tab);
        }
        self.open_in(to, tab);
        self.shelf.at = Some(SideRow::ShelfTab(tab));
        cx.notify();
    }

    /// Within its part.
    pub(super) fn order_shelf(&mut self, p: usize, tab: u64, to: usize, cx: &mut Context<Self>) {
        let v = &mut self.prefs.shelves[p].open;
        if let Some(i) = v.iter().position(|t| *t == tab) {
            shift(v, i, to);
            self.slides.turn();
        }
        cx.notify();
    }

    /// "左" and so on, for those parts beside `p` that have it open too.
    pub(super) fn also_open(&self, p: usize, tab: u64) -> String {
        let names: &[&str] = if self.parts() == 3 { &["左", "中央", "右"] } else { &["左", "右"] };
        let v: Vec<_> = (0..self.parts()).filter(|i| *i != p && self.prefs.shelves[*i].open.contains(&tab)).filter_map(|i| names.get(i).copied()).collect();
        if v.is_empty() { String::new() } else { format!("（{}でも表示中）", v.join("・")) }
    }

    /// Asks always: it goes away in every part.
    pub(super) fn ask_drop_shelf(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.shelves.tab(id).is_some() {
            self.show_dialog(Dialog::DropShelf { id }, window, cx);
        }
    }

    /// Where a shelf is open: part and place.
    pub(super) fn open_places(&self, tab: u64) -> Vec<(usize, usize)> {
        self.prefs.shelves.iter().enumerate().filter_map(|(p, v)| v.open.iter().position(|t| *t == tab).map(|i| (p, i))).collect()
    }

    pub(super) fn reopen(&mut self, tab: u64, at: &[(usize, usize)]) {
        for &(p, i) in at {
            if let Some(v) = self.prefs.shelves.get_mut(p).filter(|v| !v.open.contains(&tab)) {
                v.open.insert(i.min(v.open.len()), tab);
                v.at = tab;
            }
        }
        self.tidy_splits();
    }

    // ---- edges ----

    pub(super) fn part_widths(&self, window: &Window) -> Vec<f32> {
        let total = f32::from(window.viewport_size().width) / th().scale - 2.0 * super::frame::MARGIN;
        widths(total, &self.prefs.shelves.iter().map(|p| p.share).collect::<Vec<_>>())
    }

    /// Gives the part left of edge `i` the width `w`; only the one right of it changes with it.
    fn set_edge(&mut self, i: usize, w: f32, window: &Window, cx: &mut Context<Self>) {
        let v = self.part_widths(window);
        let (Some(a), Some(b)) = (v.get(i), v.get(i + 1)) else { return };
        let (both, least) = (a + b, LEAST.min((a + b) / 2.0));
        let w = w.clamp(least, both - least);
        let share = self.prefs.shelves[i].share + self.prefs.shelves[i + 1].share;
        self.prefs.shelves[i].share = share * w / both;
        self.prefs.shelves[i + 1].share = share * (both - w) / both;
        cx.notify();
    }

    pub(super) fn drag_part_edge(&mut self, x: Pixels, window: &Window, cx: &mut Context<Self>) {
        if let Some((i, from, start)) = self.shelf.held {
            self.set_edge(i, start + f32::from(x - from) / th().scale, window, cx);
        }
    }

    pub(super) fn step_part_edge(&mut self, i: usize, by: f32, window: &Window, cx: &mut Context<Self>) {
        if let Some(w) = self.part_widths(window).get(i) {
            self.set_edge(i, w + by * STEP, window, cx);
        }
    }

    pub(super) fn part_edge(&self, i: usize, focused: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = th();
        let on = self.drag == Some(Drag::ShelfEdge) && self.shelf.held.is_some_and(|h| h.0 == i) || focused && self.shelf.at == Some(SideRow::ShelfEdge(i));
        // A dotted grip: 2 × 22, or as much as there is of it.
        let dots = div().flex().flex_col().gap(s(2.0)).children((0..6).map(|_| div().size(s(2.0)).bg(rgb(if on { t.accent } else { t.mute })).group_hover("part-edge", |x| x.bg(rgb(t.accent)))));
        div().id(("part-edge", i)).group("part-edge").flex_none().w(s(EDGE)).h_full().flex().items_center().justify_center().occlude().cursor_col_resize()
            .child(dots)
            .tooltip(frame::tip("ドラッグで幅を変更　ダブルクリックで半分ずつ　クリックして ←→ でも変えられます"))
            .on_mouse_down(MouseButton::Left, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                w.focus(&m.shelf.focus, cx);
                m.shelf.at = Some(SideRow::ShelfEdge(i));
                let v = m.part_widths(w);
                if e.click_count == 2 {
                    m.set_edge(i, (v[i] + v[i + 1]) / 2.0, w, cx);
                } else {
                    m.shelf.held = Some((i, e.position.x, v[i]));
                    m.drag = Some(Drag::ShelfEdge);
                }
                cx.notify();
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn widths_of_the_parts() {
        let w = |total: f32, v: &[f32]| widths(total, v).into_iter().map(|w| w.round()).collect::<Vec<_>>();
        assert_eq!(w(1000.0, &[1.0]), [1000.0]);
        assert_eq!(w(1008.0, &[3.0, 1.0]), [750.0, 250.0]);
        // The least width goes first, whatever the shares are, and nothing is lost.
        assert_eq!(w(1008.0, &[0.95, 0.05]), [820.0, 180.0]);
        assert_eq!(w(816.0, &[8.0, 1.0, 1.0]), [440.0, 180.0, 180.0]);
        assert_eq!(w(616.0, &[5.0, 4.0, 1.0]), [233.0, 187.0, 180.0]);
        assert_eq!(w(316.0, &[8.0, 1.0, 1.0]), [100.0, 100.0, 100.0]);
        assert_eq!(w(0.0, &[1.0, 1.0]), [0.0, 0.0]);
    }

    #[test]
    fn spots() {
        for x in [Spot::Part(2), Spot::Tab(0, 17)] {
            assert_eq!(Spot::of(&x.zone()), Some(x));
        }
        assert_eq!(Spot::of("A/b"), None);
    }
}
