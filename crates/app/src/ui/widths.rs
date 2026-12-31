//! Widths of the columns of the list: dragging their borders, fitting them to what is in them.
use super::details::kind_name;
use super::frame::Drag;
use super::memory::{NAME, column_name, column_width};
use super::*;
use clio_catalog::{PanePref, Seen};
use std::collections::BTreeMap;

/// Width of the part of a border that can be grabbed, and how far an arrow key moves it.
pub(super) const GRIP: f32 = 9.0;
const STEP: f32 = 8.0;
/// Least widths, and the most that anything can get.
const LEAST: f32 = 40.0;
pub(super) const LEAST_NAME: f32 = 120.0;
const MOST: f32 = 2000.0;
/// Kept among the widths: how much wider than its pane the user has made the list.
const OVER: &str = "over";
/// Fitting to the content stops here.
const MOST_FIT: f32 = 1000.0;
/// So many texts, the longest by their number of letters, are measured exactly.
const MEASURED: usize = 50;

/// The border that is held, or that the arrow keys move.
pub(super) struct Edge {
    pub pane: usize,
    pub id: &'static str,
    from: Pixels,
    start: f32,
    /// Columns and widths to go back to.
    old: (Option<Vec<String>>, BTreeMap<String, f32>),
}

pub(super) fn least(id: &str) -> f32 {
    if id == NAME { LEAST_NAME } else { LEAST }
}

/// About how wide a text is, in halves of a wide letter.
pub(super) fn letters(s: &str) -> usize {
    s.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum()
}

impl Main {
    fn widths_in<'a>(&'a self, p: &'a PanePref) -> &'a BTreeMap<String, f32> {
        if p.columns.is_some() { &p.widths } else { &self.set.list.widths }
    }

    pub(super) fn own_widths(&self, p: &PanePref) -> BTreeMap<String, f32> {
        self.widths_in(p).clone()
    }

    pub(super) fn own_width(&self, p: &PanePref, id: &str) -> Option<f32> {
        self.widths_in(p).get(id).copied().filter(|w| w.is_finite()).map(|w| w.clamp(least(id), MOST))
    }

    pub(super) fn over(&self, p: &PanePref) -> f32 {
        self.widths_in(p).get(OVER).copied().filter(|w| w.is_finite()).unwrap_or(0.0)
    }

    /// Without one the name takes what is left.
    pub(super) fn width_of(&self, p: &PanePref, id: &str) -> Option<f32> {
        // The folder beside the name, where it is no column of its own.
        let beside = id == "path" && !self.columns_in(p).contains(&"path");
        self.own_width(p, id).or(beside.then_some(pane::PLACE_W)).or((id != NAME).then(|| column_width(id)))
    }

    fn write_width(&mut self, pane: usize, id: &str, w: f32) {
        let p = &self.tabs.pane(pane).p;
        let (columns, mut widths) = (self.columns_in(p), self.own_widths(p));
        widths.insert(id.into(), w.clamp(least(id), MOST).round());
        let all = f32::from(self.pane_at[pane].get().size.width) / th().scale;
        let beside = widths.get("path").copied().filter(|_| self.tabs.pane(pane).flat() && !columns.contains(&"path"));
        let cells = columns.iter().map(|c| widths.get(*c).copied().unwrap_or(if *c == NAME { LEAST_NAME } else { column_width(c) }));
        let over = pane::need(cells.chain(beside)) - all;
        widths.remove(OVER);
        if over >= 1.0 {
            widths.insert(OVER.into(), over.round());
        }
        let p = &mut self.tabs.pane_mut(pane).p;
        (p.columns, p.widths) = (Some(columns.into_iter().map(str::to_string).collect()), widths);
    }

    /// As it is on screen. The folder beside the name is not among the heads that can be moved.
    fn drawn(&self, pane: usize, id: &str) -> Option<f32> {
        self.head_at[pane].borrow().iter().find(|c| c.0 == id).map(|c| f32::from(c.1.size.width) / th().scale).or_else(|| self.width_of(&self.tabs.pane(pane).p, id))
    }

    /// The name stops filling the pane or giving way, or the border would not stay with the mouse.
    fn fix_name(&mut self, pane: usize) {
        if let Some(w) = self.drawn(pane, NAME).filter(|w| self.width_of(&self.tabs.pane(pane).p, NAME) != Some(w.round())) {
            self.write_width(pane, NAME, w);
        }
    }

    pub(super) fn hold_edge(&mut self, pane: usize, id: &'static str, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        window.focus(&self.focus, cx);
        self.head = None;
        if e.click_count == 2 {
            (self.edge, self.drag) = (None, None);
            return self.fit_column(pane, id, window, cx);
        }
        self.take_edge(pane, id, e.position.x);
        self.drag = Some(Drag::Width);
        cx.notify();
    }

    fn take_edge(&mut self, pane: usize, id: &'static str, from: Pixels) {
        let p = &self.tabs.pane(pane).p;
        self.edge = self.drawn(pane, id).map(|start| Edge { pane, id, from, start, old: (p.columns.clone(), p.widths.clone()) });
    }

    /// The arrow keys move the border from now on.
    pub(super) fn edge_by_key(&mut self, id: &str, cx: &mut Context<Self>) {
        let at = self.tabs.tab().at;
        if let Some(id) = self.columns_in(&self.tabs.cur().p).into_iter().find(|c| *c == id) {
            self.take_edge(at, id, px(0.0));
            self.note = Some(format!("←→ で「{}」の幅を変えられます（Esc で終わり）", column_name(id)));
        }
        cx.notify();
    }

    pub(super) fn drag_edge(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some(e) = &self.edge else { return };
        let (pane, id, w) = (e.pane, e.id, e.start + f32::from(x - e.from) / th().scale);
        let w = w.clamp(least(id), MOST).round();
        let now = self.width_of(&self.tabs.pane(pane).p, id);
        // A click alone settles nothing.
        if now == Some(w) || now.is_none() && (w - e.start).abs() < 2.0 {
            return;
        }
        self.fix_name(pane);
        self.write_width(pane, id, w);
        cx.notify();
    }

    pub(super) fn drop_edge(&mut self, cx: &mut Context<Self>) {
        let Some(e) = &self.edge else { return };
        let p = &self.tabs.pane(e.pane).p;
        if (&p.columns, &p.widths) != (&e.old.0, &e.old.1) && self.tabs.tab().at == e.pane {
            self.keep_view(Seen::Columns, cx);
        }
        cx.notify();
    }

    /// Esc while it is dragged.
    pub(super) fn give_up_edge(&mut self) {
        if let Some(e) = self.edge.take() {
            let p = &mut self.tabs.pane_mut(e.pane).p;
            (p.columns, p.widths) = e.old;
        }
    }

    /// Whether the key was about the border that was clicked last. Any other key lets go of it.
    pub(super) fn edge_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some((pane, id)) = self.edge.as_ref().map(|e| (e.pane, e.id)) else { return false };
        let (k, m) = (e.keystroke.key.as_str(), &e.keystroke.modifiers);
        let by = match k {
            "left" if !m.modified() => -STEP,
            "right" if !m.modified() => STEP,
            _ => {
                self.edge = None;
                cx.notify();
                return ["escape", "enter"].contains(&k) && !m.modified();
            }
        };
        if pane != self.tabs.tab().at {
            self.edge = None;
            return false;
        }
        self.fix_name(pane);
        if let Some(w) = self.width_of(&self.tabs.cur().p, id) {
            self.write_width(pane, id, w + by);
            self.keep_view(Seen::Columns, cx);
        }
        cx.notify();
        true
    }

    /// What a cell says. None for the name, which has more than its text.
    pub(super) fn cell_text(&self, id: &str, e: &Entry) -> String {
        let dir = e.kind == Kind::Dir;
        match id {
            NAME => self.shown_name(e).to_string(),
            "tags" => self.tags_of(e).join(", "),
            "dims" => pane::resolution(self.front_of(&e.rel).unwrap_or(e)),
            "tris" => e.meta.triangles.map_or(String::new(), listing::thousands),
            "path" => pane::place_line(&e.rel),
            "kind" => if sets::is_set(&e.rel) { words::TEXTURE_SET.into() } else if dir { kind_name(e) } else { e.ext().to_uppercase() },
            "time" | "added" => {
                let t = if id == "time" { e.mtime } else { e.added };
                if dir || t == 0 && id == "added" { String::new() } else { local_time(t) }
            }
            _ => if dir { String::new() } else { listing::file_size(e.size) },
        }
    }

    /// As wide as the widest text in it. Every row is looked at, but only the longest texts are measured: drawing
    /// letters takes long, counting them does not.
    pub(super) fn fit_column(&mut self, pane: usize, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let begun = std::time::Instant::now();
        let t = th();
        let v = self.tabs.pane(pane);
        let mut all: Vec<(usize, String)> = v.items.iter().filter_map(|i| self.entry(i)).map(|e| self.cell_text(id, e)).map(|s| (letters(&s), s)).collect();
        if all.len() > MEASURED {
            all.select_nth_unstable_by(MEASURED, |a, b| b.0.cmp(&a.0));
            all.truncate(MEASURED);
        }
        let mono = ["size", "time", "added", "tris"].contains(&id);
        let (font, size) = if mono { (t.mono.clone(), t.size_small) } else { (t.font.clone(), t.size_list) };
        let measure = |x: &str, font: &Font, size: f32| {
            let run = TextRun { len: x.len(), font: font.clone(), color: rgb(0).into(), background_color: None, underline: None, strikethrough: None };
            f32::from(window.text_system().shape_line(x.to_string().into(), s(size), &[run], None).width) / t.scale
        };
        // Beside the name: its picture, the star and the cloud.
        let sets = if v.sets.all.is_empty() { 0.0 } else { pane::TURN_W + 4.0 + 52.0 + if v.sets.inner.is_empty() { 0.0 } else { pane::INDENT + 24.0 } };
        let beside = if id == NAME { sets + t.list_row - 6.0 + 8.0 + 19.0 + if v.items.iter().filter_map(|i| self.entry(i)).any(|e| e.online) { 20.0 } else { 0.0 } } else { 0.0 };
        let widest = all.iter().map(|x| measure(&x.1, &font, size)).fold(0.0, f32::max) + beside;
        let head = measure(&format!("{} ▾", column_name(id)), &Font { weight: FontWeight::BOLD, ..t.font.clone() }, t.size_small);
        let w = widest.max(head).ceil() + 2.0;
        log(|| format!("fitted {id} to {w} of {} in {:.1} ms", v.items.len(), begun.elapsed().as_secs_f64() * 1e3));
        if self.width_of(&self.tabs.pane(pane).p, NAME).is_some() {
            self.fix_name(pane);
        }
        self.write_width(pane, id, w.min(MOST_FIT));
        self.keep_view(Seen::Columns, cx);
        cx.notify();
    }

    /// The part of the border right of a head that can be grabbed, with the line in it.
    pub(super) fn edge_grip(&self, pane: usize, id: &'static str, line: bool, between: f32, color: u32, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = th();
        let on = self.edge.as_ref().is_some_and(|e| e.pane == pane && e.id == id);
        let mid = |w: f32| s((GRIP) / 2.0) - px(w / 2.0);
        let strong = div().absolute().top(s(3.0)).bottom(s(3.0)).left(mid(2.0)).w(px(2.0));
        div().id(("edge", COLUMN_NUMBERS.iter().position(|c| *c == id).unwrap_or(0))).group("edge").absolute().top_0().h_full().right(s(-(between + GRIP) / 2.0)).w(s(GRIP)).occlude().cursor_col_resize()
            .when(line && !on, |d| d.child(div().absolute().top(s(7.0)).h(s(12.0)).left(mid(1.0)).w(px(1.0)).bg(rgb(color))))
            .child(if on { strong.bg(rgb(t.accent)) } else { strong.group_hover("edge", |x| x.bg(rgb(t.accent))) })
            .tooltip(frame::tip("ドラッグで幅を変更　ダブルクリックで中身に合わせる　クリックして ←→ でも変えられます"))
            .on_mouse_down(MouseButton::Left, cx.listener(move |m, e: &MouseDownEvent, w, cx| m.hold_edge(pane, id, e, w, cx)))
    }
}

const COLUMN_NUMBERS: [&str; 9] = {
    let mut v = [""; 9];
    let mut i = 0;
    while i < v.len() {
        v[i] = memory::COLUMNS[i].0;
        i += 1;
    }
    v
};
