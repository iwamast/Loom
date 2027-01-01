//! The file pane: toolbar, filters, tiles or list, and the bar below.
use super::slides::Way;
use super::tabs::Middle;
use super::context::On;
use super::places::coll_of;
use super::frame::{button, text, tip};
use super::frame::Drag;
use super::memory::{NAME, column_name};
use super::widths::LEAST_NAME;
use super::*;
use crate::theme::mix;
use clio_catalog::SortKey;

const PAD: f32 = 8.0;
pub(super) const GAP: f32 = 6.0;
/// Below the picture: strip, name and one more line.
const LABEL_H: f32 = 43.0;
/// Each further line of a long name, and how many there can be in all.
const NAME_H: f32 = 17.0;
const NAME_LINES: usize = 3;
/// One more line for the folder a search result is in.
const PLACE_H: f32 = 14.0;
/// Width of the folder beside a name in the list.
pub(super) const PLACE_W: f32 = 132.0;
/// Between two columns of the list.
const BETWEEN: f32 = 16.0;
/// A head changes places with a wide neighbour once the mouse is this far over it, not only at its middle.
const REACH: f32 = 40.0;
/// The sign that unfolds a set in the list, and how far its pictures are moved in.
pub(super) const TURN_W: f32 = 14.0;
pub(super) const INDENT: f32 = 18.0;
/// The pictures of an unfolded set beside the set itself, and how much smaller their icons are in the list.
const PART: f32 = 0.8;
const PART_ICON: f32 = 4.0;
/// How far the ground of an unfolded set goes beyond its tiles: a little less than half of what is between two of them, so
/// that two sets side by side do not become one.
const GROUND: f32 = 2.0;
/// Height of the heads of the columns, with what is above and below them.
const LIST_HEAD: f32 = 32.0;

/// What all tiles of a pane have in common.
struct Tiles {
    w: f32,
    flat: bool,
    what: &'static str,
    /// For the names, and below the picture without any further line of them.
    lines: usize,
    part_lines: usize,
    least: f32,
    scale: f32,
}

impl Tiles {
    fn label(&self, part: bool) -> f32 {
        self.least + (if part { self.part_lines } else { self.lines } - 1) as f32 * NAME_H
    }
}

/// Dark and round, behind an unfolded set. Only its ends are closed: in tiles they are left and right, in the list above
/// and below.
fn ground(first: bool, last: bool, across: bool) -> Div {
    let t = th();
    let r = s(t.r_pane.max(7.0));
    let d = div().absolute().bg(rgb(mix(t.pane, 0, 0.55))).border_color(rgb(t.pill_edge));
    if across {
        d.border_y_1().when(first, |d| d.rounded_l(r).border_l_1()).when(last, |d| d.rounded_r(r).border_r_1())
    } else {
        d.border_x_1().when(first, |d| d.rounded_t(r).border_t_1()).when(last, |d| d.rounded_b(r).border_b_1())
    }
}
/// Pictures up to this size (in device pixels) use the small version of a thumbnail.
pub(super) const SMALL: f32 = 128.0;

fn size_of(side: Pixels) -> Size<Pixels> {
    size(side, side)
}

fn kind_color(e: &Entry) -> u32 {
    let t = th();
    filter::kind_of(e).map_or(t.pane, |k| [t.mesh, t.texture, t.hda, t.sbsar, t.other][k])
}

pub(super) fn resolution(e: &Entry) -> String {
    e.meta.width.zip(e.meta.height).map_or(String::new(), |(w, h)| format!("{w} × {h}"))
}

/// The folder a file is in. Of long paths the end is shown, where they differ most.
fn place(rel: &str) -> Div {
    div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis_start().child(place_line(rel))
}

pub(super) fn place_line(rel: &str) -> String {
    let dir = rel.rsplit_once('/').map_or("", |(d, _)| d);
    if outside(rel) { dir.replace('/', "\\") } else { format!("/{dir}") }
}

/// Columns of the list that there is room for.
struct Fit {
    /// Width of the folder beside the name, if it is shown there.
    place: Option<f32>,
    /// Id and width, from left to right.
    cells: Vec<(&'static str, f32)>,
    /// More than the pane has: it scrolls sideways.
    width: Option<f32>,
    /// The name gets the width that is left, and its own one is the least.
    grow: bool,
}

fn head_key(pane: usize, id: &str) -> String {
    format!("head {pane} {id}")
}

/// A head of the list that is pressed or being moved.
pub(super) struct HeadDrag {
    pane: usize,
    id: &'static str,
    from: Point<Pixels>,
    /// It has been moved: letting go does not sort.
    moved: bool,
    /// The column that it would come before, or none for the end. Nothing while it would stay where it is.
    pub(super) to: Option<Option<&'static str>>,
}

/// Width of a list with columns of these widths.
pub(super) fn need(cells: impl Iterator<Item = f32>) -> f32 {
    24.0 + cells.map(|w| w + BETWEEN).sum::<f32>() - BETWEEN
}

/// The picture of a folder, `w` pixels wide.
pub(super) fn folder(w: f32, colors: [u32; 4]) -> Div {
    let [a, b, c, d] = colors;
    let r = px(w * 0.05);
    div().w(px(w)).h(px(w * 0.74)).relative()
        .child(div().absolute().top_0().left(px(w * 0.02)).w(px(w * 0.42)).h(px(w * 0.2)).rounded_t(r).bg(shade(c, d)))
        .child(div().absolute().top(px(w * 0.09)).left(px(w * 0.02)).w(px(w * 0.96)).h(px(w * 0.2)).rounded_t(r).bg(shade(c, d)))
        .child(div().absolute().top(px(w * 0.18)).left(px(w * 0.02)).w(px(w * 0.96)).h(px(w * 0.54)).rounded(r).bg(shade(a, b)))
}

/// An icon in the middle, on whole pixels of the screen, where it is as sharp as Windows made it. `n`: how many it has.
pub(super) fn sharp(image: std::sync::Arc<RenderImage>, n: u32) -> impl IntoElement {
    let draw = move |b: Bounds<Pixels>, _: (), w: &mut Window, _: &mut App| {
        let k = w.scale_factor();
        let at = |v: Pixels, len: Pixels| px(((f32::from(v) + f32::from(len) / 2.0) * k - n as f32 / 2.0).floor() / k);
        let side = px(n as f32 / k);
        let b = Bounds::new(point(at(b.left(), b.size.width), at(b.top(), b.size.height)), size_of(side));
        let _ = w.paint_image(b, b, Corners::default(), image, 0, false);
    };
    canvas(|_, _, _| (), draw).size_full()
}

impl Main {
    /// Tiles in a row, and their width: they share the row evenly.
    fn grid(&self, p: usize, window: &Window) -> (usize, f32) {
        let w = self.pane_width(p, window) - 2.0 * PAD;
        let n = (((w + GAP) / (self.tabs.pane(p).p.tile_size + GAP)) as usize).max(1);
        (n, ((w - (n - 1) as f32 * GAP) / n as f32).floor())
    }

    pub(super) fn columns(&self, window: &Window) -> usize {
        self.columns_of(self.tabs.tab().at, window)
    }

    pub(super) fn columns_of(&self, p: usize, window: &Window) -> usize {
        self.grid(p, window).0
    }

    /// `size` in pixels before the display's own scaling.
    fn folder_picture(&self, e: &Entry, size: f32, scale: f32) -> Div {
        let icon = self.icon_of_folder(&e.rel);
        self.folder_art(self.tried(&e.rel).or(self.folders.color(&e.rel)), icon.as_deref(), (size * 0.78).min(220.0), scale)
    }

    pub(super) fn picture(&mut self, e: &Entry, size: f32, scale: f32) -> AnyElement {
        // What is being made anew is still better than nothing.
        if matches!(e.thumb, ThumbState::Ready | ThumbState::Pending) {
            if let Some(i) = self.images.get((e.key, size * scale > SMALL)) {
                return img(i).size_full().object_fit(ObjectFit::Contain).into_any_element();
            }
        }
        let t = th();
        let small = size < 40.0;
        let center = div().size_full().flex().items_center().justify_center();
        if e.kind == Kind::Dir {
            return if small { center.child(self.folder_sign(&e.rel, if size < f32::from(s(24.0)) { 15.0 } else { 22.0 })) } else { center.child(self.folder_picture(e, size, scale)) }.into_any_element();
        }
        let (label, color) = match e.thumb {
            ThumbState::Failed => ("!".to_string(), t.warn),
            ThumbState::Pending | ThumbState::Ready => (if small { "" } else { "…" }.to_string(), t.dim),
            ThumbState::None => (e.ext().to_uppercase().chars().take(8).collect(), t.dim),
        };
        if small && e.thumb == ThumbState::None {
            return center.child(icon("file", 14.0, t.dim)).into_any_element();
        }
        let font = if small { 10.0 } else { (size * 0.16).clamp(10.0, 26.0) };
        center.text_color(rgb(color)).text_size(px(font)).child(label).into_any_element()
    }

    /// The icon that Windows has for a file, in a square of `size` pixels.
    pub(super) fn file_icon(&mut self, path: &std::path::Path, key: u64, there: bool, size: f32, scale: f32) -> AnyElement {
        let center = div().size_full().flex().items_center().justify_center();
        let n = shellicon::fitting(size * scale);
        let Some(Some(image)) = self.shell.get(shellicon::of(path, key, there), n) else {
            return center.child(icon("file", 14.0, th().dim)).into_any_element();
        };
        sharp(image, n).into_any_element()
    }

    fn item(&self, p: usize, e: &Entry, id: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let rel = &e.rel;
        let (r, r2) = (rel.to_string(), rel.to_string());
        // Where the menu key opens its menu.
        let mark = (p == self.tabs.tab().at && self.tabs.cur().anchor.as_ref() == Some(rel)).then(|| {
            let at = self.anchor_at.clone();
            canvas(move |b, _, _| at.set(b), |_, _, _, _| {}).absolute().size_full()
        });
        let zone = (e.kind == Kind::Dir).then(|| self.zone(rel, cx)).flatten();
        div().id(id).flex_none().on_mouse_down(MouseButton::Left, cx.listener(move |m, e, w, cx| {
            cx.stop_propagation();
            w.focus(&m.focus, cx);
            m.press_item(&r, e, w, cx)
        }))
        .on_mouse_down(MouseButton::Right, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
            cx.stop_propagation();
            m.context_on_item(&r2, e.position, w, cx)
        }))
        .when(e.kind == Kind::Dir, |d| d.on_mouse_down(MouseButton::Middle, self.middle(Middle::Folder(rel.clone()), cx)))
        .relative()
        .when(self.is_going(rel), |d| d.opacity(0.5))
        .children(mark)
        .children(zone)
    }

    /// Asks for pictures of what is on screen in all panes, then one screen further in both directions.
    pub(super) fn request(&mut self, window: &mut Window) {
        let (asks, base) = (std::mem::take(&mut self.asks), std::mem::take(&mut self.ue.asks));
        let Some(o) = &self.open else { return };
        let (mut near, mut far, mut seen, mut missing) = (vec![], vec![], vec![], 0);
        // Pictures of folders outside are made for what is on screen only.
        let mut away: Vec<&Entry> = vec![];
        let want = |e: &Entry, big| Want { id: (e.key, big), path: o.project.thumb_of(e), rel: e.rel.clone() };
        // The details panel shows its own, larger picture.
        if let Some(e) = self.part_seen().or_else(|| self.front_of(self.tabs.cur().anchor.as_ref()?)).filter(|_| self.layout.details_open) {
            if e.thumb == ThumbState::Ready {
                near.push(want(e, true));
            }
        }
        // And small ones of all pictures of a set.
        for e in self.tabs.cur().lone_set().filter(|_| self.layout.details_open).iter().flat_map(|x| x.rels()).filter_map(|r| self.entry(r)) {
            match e.thumb {
                ThumbState::Ready => near.push(want(e, false)),
                ThumbState::Pending => {
                    seen.push(e.rel.clone());
                    if outside(&e.rel) {
                        away.push(e);
                    }
                }
                _ => {}
            }
        }
        for (v, (vis, size)) in self.tabs.tab().panes.iter().zip(asks).filter_map(|(v, a)| Some((v, a?))) {
            let big = size * window.scale_factor() > SMALL;
            // A list shows icons; its pictures are still made first, for when they are wanted.
            let list = v.p.view == ViewMode::List;
            let (n, len) = (v.items.len(), vis.len());
            let vis = vis.start.min(n)..vis.end.min(n);
            // Of a set those that can be seen.
            let shown = |r: Range<usize>| v.items[r].iter().flat_map(|r| v.sets.all.get(r).map_or_else(|| vec![r], |x| x.pile.iter().map(|n| &x.parts[*n].rel).collect())).collect::<Vec<_>>();
            let now = shown(vis.clone());
            seen.extend(now.iter().map(|r| r.to_string()));
            for e in now.into_iter().filter_map(|r| self.entry(r)) {
                if e.thumb == ThumbState::Pending {
                    missing += usize::from(!list);
                    if outside(&e.rel) {
                        away.push(e);
                    }
                } else if !list && e.thumb == ThumbState::Ready && !self.images.has((e.key, big)) {
                    missing += 1;
                    near.push(want(e, big));
                }
            }
            for r in shown(vis.end..(vis.end + len).min(n)).into_iter().chain(shown(vis.start.saturating_sub(len)..vis.start)) {
                if let Some(e) = self.entry(r).filter(|e| !list && e.thumb == ThumbState::Ready) {
                    far.push(want(e, big));
                }
            }
        }
        for e in self.shelf_files() {
            if e.thumb == ThumbState::Pending {
                seen.push(e.rel.clone());
                if outside(&e.rel) && !away.iter().any(|a| a.rel == e.rel) {
                    away.push(e);
                }
            } else if e.thumb == ThumbState::Ready && !self.images.has((e.key, false)) {
                near.push(want(e, false));
            }
        }
        for (rel, big) in base {
            let Some(e) = self.entry(&rel) else { continue };
            if e.thumb == ThumbState::Pending {
                missing += 1;
                if outside(&rel) && !away.iter().any(|a| a.rel == rel) {
                    away.push(e);
                }
                seen.push(rel);
            } else if e.thumb == ThumbState::Ready && !self.images.has((e.key, big)) {
                missing += 1;
                near.push(want(e, big));
            }
        }
        let sent = (seen, away.iter().map(|e| (e.rel.clone(), e.key)).collect::<Vec<_>>());
        let n = sent.0.len();
        if self.sent_visible != sent {
            o.engine.set_visible(sent.0.clone(), away.into_iter().cloned().collect());
            self.sent_visible = sent;
        }
        near.append(&mut far);
        self.images.frame(near, window);
        self.shell.trim(window);
        if missing == 0 && self.loaded && !self.ready_logged && !self.shell.waiting() {
            self.ready_logged = true;
            window.on_next_frame(move |_, _| log(|| format!("ready: {n} items on screen")));
        }
    }

    /// Lines that the longest name needs in tiles of this width. All rows are equally high, so it counts for all of them.
    /// The pictures of unfolded sets have to do with what there is, or everything would move up and down with them.
    pub(super) fn name_lines(&self, p: usize, w: f32, window: &Window) -> usize {
        let v = self.tabs.pane(p);
        Self::lines_of(v.items.iter().filter(|r| !v.sets.inner.contains_key(*r)).map(|rel| rel.rsplit('/').next().unwrap_or(rel).trim_end_matches(sets::MARK)), w, window)
    }

    pub(super) fn lines_of<'a>(names: impl Iterator<Item = &'a str>, w: f32, window: &Window) -> usize {
        let mut longest = (0, "");
        for name in names {
            // A letter takes half a wide one for each of its bytes at most.
            if name.len() > longest.0 {
                longest = longest.max((widths::letters(name), name));
            }
        }
        let t = th();
        let run = TextRun { len: longest.1.len(), font: Font { weight: FontWeight::MEDIUM, ..t.font.clone() }, color: rgb(0).into(), background_color: None, underline: None, strikethrough: None };
        // A little less than there is: others of that length may have wider letters.
        let lines = window.text_system().shape_text(longest.1.to_string().into(), s(t.size_list), &[run], Some(s((w - 16.0) * 0.95)), None);
        lines.map_or(1, |l| l.iter().map(|l| l.wrap_boundaries().len() + 1).sum::<usize>()).clamp(1, NAME_LINES)
    }

    fn tiles_of(&self, p: usize, window: &Window) -> Tiles {
        let (w, flat, what) = (self.grid(p, window).1, self.tabs.pane(p).flat(), self.tile_line());
        let lines = self.name_lines(p, w, window);
        let least = LABEL_H - if what == "none" { PLACE_H } else { 0.0 } + if flat { PLACE_H } else { 0.0 };
        // The pictures of unfolded sets are smaller, but not their letters. Above them is room for more lines.
        let inner = &self.tabs.pane(p).sets.inner;
        let part_lines = if inner.is_empty() { lines } else {
            let need = Self::lines_of(inner.keys().map(|r| r.rsplit('/').next().unwrap_or(r)), w * PART, window);
            need.min(lines + (w * (1.0 - PART) / NAME_H) as usize)
        };
        Tiles { w, flat, what, lines, least, part_lines, scale: window.scale_factor() }
    }

    fn tile_rows(&mut self, p: usize, rows: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<Div> {
        let (cols, n) = (self.grid(p, window).0, self.tabs.pane(p).items.len());
        let g = self.tiles_of(p, window);
        let h = g.w + g.label(false);
        let place = |i: usize| point(s((i % cols) as f32 * (g.w + GAP)), s((i / cols) as f32 * (h + GAP)));
        // The list asks for one row to measure it before it asks for what is on screen: the last call counts.
        self.asks[p] = Some((rows.start * cols..rows.end * cols, f32::from(s(g.w - 4.0))));
        rows.map(|r| {
            let mut row = div().relative().flex().h(s(h + GAP)).pl(s(PAD)).pt(s(GAP)).gap(s(GAP)).children(self.set_grounds(p, r * cols..((r + 1) * cols).min(n), g.w, h + GAP));
            for i in r * cols..((r + 1) * cols).min(n) {
                let v = self.tabs.pane(p);
                let Some(e) = self.entry(&v.items[i]).cloned() else { continue };
                let (key, glide) = (sets::item_key(v.id, &e.rel), !v.sets.all.is_empty());
                let part = v.sets.inner.get(&e.rel).map(|x| v.sets.part_light(&x.0));
                let going = self.is_going(&e.rel);
                let item = self.item(p, &e, i, cx);
                let tile = self.tile(p, &e, item, None, &g, cx);
                let tile = match part {
                    Some(light) => div().flex_none().w(s(g.w)).h(s(h)).flex().items_end().justify_center().child(tile.when(light < 1.0, |d| d.opacity(if going { light * 0.5 } else { light }))).into_any_element(),
                    None => tile.into_any_element(),
                };
                let from = self.tabs.pane(p).sets.before(i).filter(|_| part.is_none()).map(|(t, old)| (t, place(old) - place(i)));
                row = row.child(if glide { self.slides.wrap(key, Point::default(), tile).enter(from).into_any_element() } else { tile });
            }
            row
        })
        .collect()
    }

    /// `back`: what it is in its set, while it goes back there. Nothing can be done with it then.
    fn tile(&mut self, p: usize, e: &Entry, item: Stateful<Div>, back: Option<String>, g: &Tiles, cx: &mut Context<Self>) -> Stateful<Div> {
        let (t, what, flat, scale) = (th(), g.what, g.flat, g.scale);
        let v = self.tabs.pane(p);
        let part = back.is_some() || v.sets.inner.contains_key(&e.rel);
        let (w, lines) = if part { ((g.w * PART).round(), g.part_lines) } else { (g.w, g.lines) };
        let side = w - 4.0;
        // That of a whole tile also for small ones, or another picture would be needed for them.
        let px_side = f32::from(s(g.w - 4.0));
        let ground = if p == self.tabs.tab().at { t.pane } else { t.pane_off };
        let (dir, on) = (e.kind == Kind::Dir, back.is_none() && v.selected.contains(&e.rel));
        // Its set is selected, and so it is, too.
        let with = !on && v.sets.inner.get(&e.rel).is_some_and(|x| v.selected.contains(&x.0));
        let set = v.sets.all.get(&e.rel).map(|x| (self.set_button(p, &e.rel, x, cx), self.top_of(x)));
        let role = back.clone().or_else(|| self.role_in(v, &e.rel));
        // Right above its name, which stays in line with the names of files.
        let pic = if dir { div().size_full().flex().items_end().justify_center().child(self.folder_picture(e, px_side, scale))
            .into_any_element() } else if let Some((_, top)) = set.as_ref().filter(|x| !x.1.is_empty()) { self.pile(top, side, scale).into_any_element() } else { self.picture(e, px_side, scale) };
        let more = match what {
            _ if dir => String::new(),
            "time" => local_time(e.mtime),
            "size" => listing::file_size(e.size),
            // Only pictures have one; the others say what they are.
            "dims" if !resolution(self.front_of(&e.rel).unwrap_or(e)).is_empty() => resolution(self.front_of(&e.rel).unwrap_or(e)),
            _ if set.is_some() => words::TEXTURE_SET.into(),
            _ => e.ext().to_uppercase(),
        };
        let more = match role {
            Some(r) if !more.is_empty() => format!("{r}　{more}"),
            Some(r) => r,
            None => more,
        };
        let ring = if on { t.accent } else if dir { ground } else { t.raised };
        let faint = if on { t.faint_on } else { t.faint };
        let name = self.rename_box(self.tabs.pane(p).id, &e.rel, cx).filter(|_| back.is_none())
            .unwrap_or_else(|| div().whitespace_normal().text_ellipsis().line_clamp(lines).child(self.shown_name(e).to_string()).text_size(s(t.size_list)).font_weight(FontWeight::MEDIUM).text_color(rgb(t.item)).when(dir, |d| d.text_center()));
        let label = div().px(s(6.0)).pt(s(4.0)).child(name)
            .when(what != "none", |d| d.child(text(more).text_size(s(t.size_tiny)).quiet(faint)))
            .when(flat, |d| d.child(place(&e.rel).text_size(s(t.size_tiny)).quiet(faint)));
        item.w(s(w))
            .h(s(w + g.label(part)))
            .relative()
            .overflow_hidden()
            .rounded(s(t.r_button))
            .border(s(2.0))
            .border_color(rgb(ring))
            .bg(rgb(if dir && !on { ground } else if on { t.selected } else if with { mix(t.raised, t.selected, 0.55) } else { t.raised }))
            .when(!on, |d| d.group(LIT).hover(|x| x.bg(rgb(t.hover)).border_color(rgb(t.hover))))
            .child(div().relative().size(s(side)).when(!dir && set.is_none(), |d| d.bg(rgb(t.thumb))).child(pic).children(set.map(|x| x.0)))
            .when(!dir, |d| d.child(div().h(s(3.0)).w_full().bg(rgb(kind_color(e)))))
            .child(label)
            .children(self.badges(e))
    }

    /// Pictures on their way back into their sets. They are in no list any more, and lie over it.
    fn sets_closing(&mut self, p: usize, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let gone = self.going_back(p);
        if gone.is_empty() {
            return None;
        }
        let (t, list) = (th(), self.tabs.pane(p).p.view == ViewMode::List);
        // Not over the heads of the columns.
        let top = if list { s(LIST_HEAD) } else { px(0.0) };
        let origin = self.pane_at[p].get().origin + point(px(0.0), top);
        let g = self.tiles_of(p, window);
        let all: Vec<_> = gone.into_iter().enumerate().map(|(i, (e, role, at, light))| {
            let place = div().absolute().left(at.origin.x - origin.x).top(at.origin.y - origin.y).w(at.size.width).h(at.size.height).flex().opacity(light);
            if list {
                let icon_size = t.list_row - 6.0 - PART_ICON;
                let pic = match &self.open {
                    Some(o) => self.file_icon(&o.project.abs(&e.rel), e.key, !e.online, f32::from(s(icon_size)), g.scale),
                    None => div().into_any_element(),
                };
                return place.items_center().gap(s(8.0)).pl(s(12.0 + TURN_W + INDENT + 4.0 + PART_ICON / 2.0)).text_size(s(t.size_list)).text_color(rgb(t.item))
                    .child(div().flex_none().size(s(icon_size)).mr(s(PART_ICON / 2.0)).child(pic)).child(text(self.shown_name(&e).to_string()));
            }
            let tile = self.tile(p, &e, div().id(("back", i)).flex_none(), Some(role), &g, cx);
            place.items_end().justify_center().child(tile)
        }).collect();
        Some(div().absolute().left_0().right_0().bottom_0().top(top).overflow_hidden().children(all))
    }

    /// One dark ground behind an unfolded set and its pictures, also from one row to the next.
    fn set_grounds(&self, p: usize, row: Range<usize>, w: f32, h: f32) -> Vec<Div> {
        let (v, mut out, mut i) = (self.tabs.pane(p), vec![], row.start);
        while i < row.end {
            let from = i;
            let id = v.open_at(i);
            i += 1;
            let Some(id) = id else { continue };
            while i < row.end && v.open_at(i) == Some(id) {
                i += 1;
            }
            let (first, last) = (v.items[from] == id, v.open_at(i) != Some(id));
            let (at, n) = ((from - row.start) as f32, (i - from) as f32);
            // Over the edge where it goes on.
            let left = if first { PAD - GROUND + at * (w + GAP) } else { -2.0 };
            let right = if last { PAD - GAP + GROUND + (at + n) * (w + GAP) } else { PAD * 2.0 + 2.0 + (at + n) * (w + GAP) };
            out.push(ground(first, last, true).top(s(GAP - GROUND)).left(s(left)).w(s(right - left)).h(s(h - GAP + 2.0 * GROUND)).opacity(v.sets.ground_light(id, from)));
        }
        out
    }

    fn columns_that_fit(&self, p: usize, window: &Window) -> Fit {
        let v = self.tabs.pane(p);
        let ids = self.columns_in(&v.p);
        let mut cells: Vec<_> = ids.iter().map(|c| (*c, self.width_of(&v.p, c).unwrap_or(LEAST_NAME))).collect();
        let need = need(cells.iter().map(|c| c.1));
        let all = self.pane_width(p, window);
        // Where files of several folders are listed, their folder stands beside the name if there is room and no column for it.
        // Once it was given a width it stays, and the list scrolls sideways.
        let own = self.own_width(&v.p, "path");
        let place = own.or(Some(PLACE_W).filter(|w| need + w + BETWEEN <= all)).filter(|_| v.flat() && !ids.contains(&"path"));
        let mut need = need + place.map_or(0.0, |w| w + BETWEEN);
        // A name with a width of its own gives way when the pane gets narrower than it was then, and is as wide as before
        // when there is room again. What the user made wider than the pane stays so.
        let grow = self.width_of(&v.p, NAME).is_none();
        if let Some(name) = cells.iter_mut().find(|c| c.0 == NAME).filter(|_| !grow) {
            let give = (need - all - self.over(&v.p)).clamp(0.0, name.1 - LEAST_NAME);
            name.1 -= give;
            need -= give;
        }
        Fit { place, cells, width: (need > all).then_some(need), grow }
    }

    /// The mouse moves with a head pressed. Whether it is about that.
    pub(super) fn move_head(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let Some(h) = self.head.as_mut().filter(|h| self.drag == Some(Drag::Column) || self.drag.is_none() && !h.moved) else { return false };
        if !h.moved && (at.x - h.from.x).abs() < px(5.0) {
            return true;
        }
        let cells = self.head_at[h.pane].borrow();
        let to = cells.iter().position(|c| c.0 == h.id).and_then(|own| {
            let over = |b: &Bounds<Pixels>| (b.size.width / 2.0).min(s(REACH));
            let left = cells[..own].iter().position(|c| at.x < c.1.right() - over(&c.1));
            let right = cells[own + 1..].iter().rposition(|c| at.x > c.1.left() + over(&c.1));
            left.or(right.map(|i| own + i + 2))
        }).map(|i| cells.get(i).map(|c| c.0));
        drop(cells);
        let (first, id, press, key) = (!h.moved, h.id, h.from, head_key(h.pane, h.id));
        let news = first || h.to != to;
        (h.moved, h.to) = (true, to);
        if first {
            self.grab(key, Way::Across, press, at, column_name(id).into(), None);
        }
        if self.pull(at) || news {
            cx.notify();
        }
        self.drag = Some(Drag::Column);
        true
    }

    pub(super) fn drop_head(&mut self, cx: &mut Context<Self>) {
        let Some((id, to)) = self.head.as_mut().map(|h| (h.id, h.to.take())) else { return };
        if let Some(before) = to {
            // The end is behind the last one that is drawn.
            let last = self.head_at[self.tabs.tab().at].borrow().last().map(|c| c.0);
            let all = self.columns_in(&self.tabs.cur().p);
            let next = last.and_then(|l| all.iter().position(|c| *c == l)).and_then(|i| all.get(i + 1)).copied();
            self.place_column(id, before.or(next), cx);
        }
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn head_places(&self, p: usize) -> Vec<(&'static str, Bounds<Pixels>)> {
        self.head_at[p].borrow().clone()
    }

    fn list_head(&self, p: usize, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let fit = self.columns_that_fit(p, window);
        self.head_at[p].borrow_mut().clear();
        let held = self.head.as_ref().filter(|h| h.pane == p && self.drag == Some(Drag::Column));
        let last = fit.cells.last().map(|c| c.0);
        // They make room for the one that is dragged. The folder goes with the name.
        let n = fit.cells.len();
        let index = |id: &str| fit.cells.iter().position(|c| c.0 == id);
        let room = held.and_then(|h| {
            let own = index(h.id)?;
            let to = h.to?.map_or(Some(n), index)?;
            let w = self.slides.place(&head_key(p, h.id))?.size.width + s(BETWEEN + if h.id == NAME { fit.place.map_or(0.0, |w| w + BETWEEN) } else { 0.0 });
            Some((own, to, w))
        });
        let aside = |id: &str| point(room.zip(index(id)).map_or(px(0.0), |((own, to, w), i)| w * slides::aside(i, own, to)), px(0.0));
        let gone = |id: &str| held.is_some_and(|h| h.id == id);
        let cell = |id: &'static str, cx: &mut Context<Self>| {
            let key = match id {
                NAME => Some(SortKey::Name),
                "size" => Some(SortKey::Size),
                "time" => Some(SortKey::Modified),
                "kind" => Some(SortKey::Type),
                "dims" => Some(SortKey::Resolution),
                "tris" => Some(SortKey::Triangles),
                _ => None,
            };
            let mark = match (Some(self.tabs.pane(p).p.sort) == key, self.tabs.pane(p).p.descending) {
                (false, _) => "",
                (true, false) => " ▴",
                (true, true) => " ▾",
            };
            div().id(id).relative().h_full().flex().items_center().cursor_pointer().hover(|x| x.text_color(rgb(t.item)))
                .when(gone(id), |d| d.opacity(0.0))
                .tooltip(tip(if key.is_some() { "クリックで並べ替え　ドラッグで列を移動　右クリックで項目を選ぶ" } else { "ドラッグで列を移動　右クリックで項目を選ぶ" }))
                .child(text(format!("{}{mark}", column_name(id))))
                .child(self.edge_grip(p, id, last != Some(id) || id == NAME && fit.place.is_some(), BETWEEN, t.divider, cx))
                .on_mouse_down(MouseButton::Left, cx.listener(move |m, e: &MouseDownEvent, _, _| m.head = Some(HeadDrag { pane: p, id, from: e.position, moved: false, to: None })))
                .on_mouse_down(MouseButton::Right, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    m.open_context(On::Columns, vec![id.into()], e.position, w, cx)
                }))
                .when_some(key, |d, key| d.on_click(cx.listener(move |m, _, _, cx| {
                    if !m.head.as_ref().is_some_and(|h| h.moved) {
                        m.sort_by(key, cx);
                    }
                })))
        };
        let put = |id: &'static str, d: AnyElement| {
            let at = self.head_at[p].clone();
            self.slides.wrap(head_key(p, id), aside(id), d).see(move |b| at.borrow_mut().push((id, b))).into_any_element()
        };
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(s(BETWEEN))
            .h(s(26.0))
            .mx(s(6.0))
            .mt(s(4.0))
            .mb(s(2.0))
            .px(s(6.0))
            .rounded(s(t.r_band))
            .bg(rgb(t.band))
            .text_color(rgb(t.heading))
            .text_size(s(t.size_small))
            .font_weight(FontWeight::BOLD)
            .on_mouse_down(MouseButton::Right, cx.listener(|m, e: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                m.open_context(On::Columns, vec![], e.position, w, cx)
            }))
            .children(fit.cells.iter().flat_map(|&(id, w)| {
                if id == NAME {
                    // The folder stays beside the name.
                    let name = cell(id, cx);
                    let name = if fit.grow { name.flex_1().min_w(s(w)) } else { name.w(s(w)).flex_none() };
                    return [Some(put(id, name.into_any_element())), fit.place.map(|w| div().relative().h_full().flex().items_center().w(s(w)).flex_none().child(self.edge_grip(p, "path", last != Some(NAME), BETWEEN, t.divider, cx)).when(gone(NAME), |d| d.opacity(0.0)).child(text("場所"))).map(|d| self.slides.wrap(format!("place {p}"), aside(NAME), d).into_any_element())];
                }
                [Some(put(id, cell(id, cx).w(s(w)).flex_none().when(["size", "tris"].contains(&id), |d| d.justify_end()).into_any_element())), None]
            }).flatten().collect::<Vec<_>>())
    }

    fn list_rows(&mut self, p: usize, rows: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = th();
        let full = t.list_row - 6.0;
        self.asks[p] = Some((rows.clone(), f32::from(s(full))));
        let (scale, fit, flat) = (window.scale_factor(), self.columns_that_fit(p, window), self.tabs.pane(p).flat());
        rows.filter_map(|i| {
            let e = self.entry(&self.tabs.pane(p).items[i]).cloned()?;
            let v = self.tabs.pane(p);
            let (dir, on) = (e.kind == Kind::Dir, v.selected.contains(&e.rel));
            let with = !on && v.sets.inner.get(&e.rel).is_some_and(|x| v.selected.contains(&x.0));
            let (open, role, part) = (v.open_at(i).is_some(), self.role_in(v, &e.rel), v.sets.inner.contains_key(&e.rel));
            let (key, glide) = (sets::item_key(v.id, &e.rel), !v.sets.all.is_empty());
            let under = v.open_at(i).map(|id| ground(!part, v.open_at(i + 1) != Some(id), false).opacity(v.sets.ground_light(id, i)));
            let light = v.sets.inner.get(&e.rel).map_or(1.0, |x| v.sets.part_light(&x.0));
            let icon_size = if part { full - PART_ICON } else { full };
            let set = v.sets.all.get(&e.rel).map(|x| (x.parts.len(), (x.hits < x.parts.len()).then(|| listing::fill(words::PARTLY, &[&x.hits, &x.parts.len()]))));
            let some = !v.sets.all.is_empty();
            let faint = if on { t.faint_on } else { t.faint };
            let turn = set.is_some().then(|| {
                let id = e.rel.clone();
                div().id("turn").debug_selector(|| "set".into()).size_full().flex().items_center().justify_center().rounded(s(3.0)).cursor_pointer().group(LIT).hover(|x| x.bg(rgb(t.hover)))
                    .tooltip(tip(self.set.keys.hint(if open { words::FOLD } else { words::UNFOLD }, "fold-set"))).child(icon(if open { "down" } else { "right" }, 11.0, t.dim))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_click(cx.listener(move |m, _, _, cx| m.turn_set(p, &id, cx)))
            });
            let pic = match &self.open {
                _ if set.is_some() => div().size_full().flex().items_center().justify_center().child(icon("layers", 15.0, t.texture)).into_any_element(),
                Some(o) if !dir => self.file_icon(&o.project.abs(&e.rel), e.key, !e.online, f32::from(s(icon_size)), scale),
                _ => self.picture(&e, f32::from(s(icon_size)), scale),
            };
            let dim = |x: String, w: f32| text(x).w(s(w)).flex_none().quiet(if on { t.dim_on } else { t.dim });
            let mono = |x: String, w: f32| dim(x, w).font(t.mono.clone()).text_size(s(t.size_small));
            let own = fit.cells.iter().find(|c| c.0 == NAME).map_or(LEAST_NAME, |c| c.1);
            let mut name = Some(
                div().when(fit.grow, |d| d.flex_1().min_w(s(own))).when(!fit.grow, |d| d.w(s(own)).flex_none().overflow_hidden()).flex().items_center().gap(s(8.0))
                    .when(some, |d| d.child(div().flex_none().w(s(TURN_W)).h(s(18.0)).mr(s(-4.0)).when(part, |d| d.w(s(TURN_W + INDENT))).children(turn)))
                    .child(div().flex_none().size(s(icon_size)).when(part, |d| d.mx(s(PART_ICON / 2.0))).child(pic))
                    .child(self.rename_box(self.tabs.pane(p).id, &e.rel, cx).unwrap_or_else(|| text(self.shown_name(&e).to_string()).min_w_0()))
                    .children(role.or(set.as_ref().map(|x| listing::fill(words::PICTURES, &[&x.0]))).map(|r| div().id("role").flex_none().text_size(s(t.size_small)).quiet(faint).child(r).when_some(set.and_then(|x| x.1), |d, x| d.tooltip(tip(x)))))
                    .when(flat && fit.place.is_none(), |d| d.child(place(&e.rel).flex_1().text_size(s(t.size_small)).quiet(if on { t.faint_on } else { t.faint })))
                    .when(self.starred(&e.rel), |d| d.child(icon("star-on", 11.0, t.warn)))
                    .when(e.online, |d| d.child(icon("cloud", 12.0, if on { t.dim_on } else { t.dim }))),
            );
            let mut folder = fit.place.map(|w| place(&e.rel).w(s(w)).flex_none().quiet(if on { t.dim_on } else { t.dim }));
            let cells: Vec<_> = fit.cells.iter().flat_map(|&(id, w)| if id == NAME { [name.take(), folder.take()] } else { [Some(match id {
                "tags" | "dims" | "kind" => dim(self.cell_text(id, &e), w),
                "time" | "added" => mono(self.cell_text(id, &e), w),
                "path" => place(&e.rel).w(s(w)).flex_none().quiet(if on { t.dim_on } else { t.dim }),
                _ => mono(self.cell_text(id, &e), w).text_right(),
            }), None] }).flatten().collect();
            let color = if on { Some(t.selected) } else if with { Some(mix(t.pane, t.selected, 0.55)) } else { None };
            let row = self.item(p, &e, i, cx)
                .w_full()
                .h(s(t.list_row))
                .px(s(12.0))
                .flex()
                .items_center()
                .gap(s(BETWEEN))
                .text_size(s(t.size_list))
                .text_color(rgb(t.item))
                .when(!on, |d| d.group(LIT));
            let row = match under {
                // What the row says for itself lies on the ground, with its edge around it.
                Some(u) => {
                    let (first, last) = (!part, self.tabs.pane(p).open_at(i + 1) != self.tabs.pane(p).open_at(i));
                    let face = div().absolute().left(s(5.0)).right(s(5.0)).top(px(if first { 2.0 } else { 0.0 })).bottom(px(if last { 2.0 } else { 0.0 })).rounded(s(t.r_button))
                        .when_some(color, |d, c| d.bg(rgb(c))).when(!on, |d| d.group_hover(LIT, |x| x.bg(rgb(t.band))));
                    row.child(u.left(s(4.0)).right(s(4.0)).top(px(if first { 1.0 } else { 0.0 })).bottom(px(if last { 1.0 } else { 0.0 }))).child(face)
                        .child(div().relative().flex_1().min_w_0().h_full().flex().items_center().gap(s(BETWEEN)).when(light < 1.0, |d| d.opacity(light)).children(cells))
                }
                None => row.when_some(color, |d, c| d.bg(rgb(c))).when(!on, |d| d.hover(|x| x.bg(rgb(t.band)))).children(cells),
            };
            let from = self.tabs.pane(p).sets.before(i).filter(|_| !part).map(|(t, old)| (t, point(px(0.0), s((old as f32 - i as f32) * th().list_row))));
            Some(if glide { self.slides.wrap(key, Point::default(), row).enter(from).into_any_element() } else { row.into_any_element() })
        })
        .collect()
    }

    /// In place of the panes while no project is open.
    pub(super) fn welcome(&self, cx: &mut Context<Self>) -> Div {
        let hint = if self.opening > 0 && self.error.is_none() { "開いています…" } else { "プロジェクトのフォルダを選んでください" };
        div().size_full().flex().flex_col().gap(s(12.0)).items_center().justify_center().bg(rgb(th().pane)).quiet(th().dim).child(hint)
            .child(button("pick", "フォルダを開く…").on_click(cx.listener(|m, _, w, cx| m.pick_folder(w, cx))))
    }

    pub(super) fn pane(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = th();
        let (w, h) = self.pane_size(i, window);
        let mut frame = div().w(s(w));
        if self.tabs.tab().vertical && self.tabs.tab().panes.len() > 1 {
            // A share of the height that is there: the editor of the bars takes some of it.
            frame.style().flex_grow = Some(h);
            frame.style().flex_shrink = Some(1.0);
            frame = frame.flex_basis(px(0.0)).min_h_0();
        } else {
            frame = frame.flex_none().h_full();
        }
        let pane = frame.id(("pane", self.tabs.pane(i).id)).flex().flex_col().bg(rgb(if i == self.tabs.tab().at { t.pane } else { t.pane_off })).border_1().border_color(rgb(if t.frame && i == self.tabs.tab().at { t.accent } else { t.pane_edge })).rounded(s(t.r_pane)).overflow_hidden()
            // Before anything inside reacts to the click.
            .capture_any_mouse_down(cx.listener(move |m, _, _, cx| m.activate(i, cx)));
        let at = self.pane_at[i].clone();
        let folder = self.tabs.pane(i).p.folder.clone();
        let files = div().flex_1().min_h_0().relative().child(canvas(move |b, _, _| at.set(b), |_, _, _, _| {}).absolute().size_full()).children(self.zone(&folder, cx));
        let files = if self.tabs.pane(i).items.is_empty() {
            let hint = match (self.loaded, self.tabs.pane(i).narrowed()) {
                (false, _) => "読み込み中…",
                (true, true) => "条件に合うファイルがありません",
                (true, false) => match coll_of(&folder) {
                    Some(c) if self.is_auto(c) => "いま、条件に合うファイルはありません",
                    Some(_) => "まだ何も入っていません。ファイルをドラッグするか、右クリックの「コレクションに追加…」で入れられます",
                    None => "このフォルダは空です",
                },
            };
            let (hint, again) = self.outside_hint(i, cx).unwrap_or((hint.into(), None));
            let clear = self.tabs.pane(i).narrowed().then(|| {
                let search = self.tabs.pane(i).searching();
                button("clear2", if search { "検索をやめる" } else { "フィルタを解除" }).on_click(cx.listener(move |m, _, _, cx| if search { m.stop_search(cx) } else { m.clear_filter(cx) }))
            });
            files.flex().flex_col().gap(s(12.0)).items_center().justify_center().quiet(t.dim).child(div().px(s(16.0)).text_center().child(hint)).children(again).children(clear)
        } else {
            match self.tabs.pane(i).p.view {
                ViewMode::Tile => {
                    let rows = self.tabs.pane(i).items.len().div_ceil(self.grid(i, window).0);
                    files.child(uniform_list("tiles", rows, cx.processor(move |m, r, w, cx| m.tile_rows(i, r, w, cx))).track_scroll(&self.tabs.pane(i).scroll).size_full())
                }
                ViewMode::List => {
                    let width = self.columns_that_fit(i, window).width;
                    let list = div().h_full().flex().flex_col().when_some(width, |d, w| d.w(s(w))).when(width.is_none(), |d| d.w_full()).child(self.list_head(i, window, cx)).child(
                        div().flex_1().min_h_0().child(uniform_list("list", self.tabs.pane(i).items.len(), cx.processor(move |m, r, w, cx| m.list_rows(i, r, w, cx))).track_scroll(&self.tabs.pane(i).scroll).size_full()),
                    );
                    // The heads and the rows move together. The wheel stays with the rows, and goes sideways with Shift.
                    let handle = self.sideways[i].clone();
                    if width.is_none() {
                        handle.set_offset(Point::default());
                    }
                    files.child(div().id("sideways").size_full().overflow_x_scroll().restrict_scroll_to_axis().track_scroll(&handle).child(list)).children(width.map(|all| {
                        let (seen, off) = (self.pane_width(i, window), -f32::from(handle.offset().x) / t.scale);
                        div().absolute().bottom(px(0.0)).left(s(off * seen / all)).w(s(seen * seen / all)).h(s(3.0)).rounded(s(1.5)).bg(rgb(t.mute))
                    }))
                }
            }
        };
        if self.sets_moving(i) {
            window.request_animation_frame();
        }
        let files = files.children(self.sets_closing(i, window, cx)).on_mouse_down(MouseButton::Left, cx.listener(|m, _, _, cx| {
            m.tabs.cur_mut().selected.clear();
            cx.notify();
        }))
        .on_mouse_down(MouseButton::Right, cx.listener(|m, e: &MouseDownEvent, w, cx| {
            m.tabs.cur_mut().selected.clear();
            m.open_context(On::Blank, vec![], e.position, w, cx);
        }));
        pane.child(self.toolbar(i, w, cx)).children(self.place_bar(i, cx)).children(self.tabs.pane(i).filters_open.then(|| self.filter_bar(i, cx))).child(files.children(self.form_panel(self.tabs.pane(i).id, w - 2.0, window, cx))).child(self.bottom_bar(i, w, cx))
    }

    fn toolbar(&self, p: usize, width: f32, cx: &mut Context<Self>) -> Div {
        let t = th();
        let active = self.tabs.tab().at == p;
        let folder = &self.tabs.pane(p).p.folder;
        // The whole way down to this folder; every part leads there.
        let mut crumbs: Vec<(String, String)> = vec![];
        let base = self.external.root_of(folder).map(str::to_string);
        if coll_of(folder).is_some() {
            crumbs.push((format!("コレクション：{}", self.place_name(folder)), folder.clone()));
        } else if let Some(root) = &base {
            crumbs.push((self.place_text(root), root.clone()));
            for (i, _) in folder.match_indices('/').chain([(folder.len(), "")]).filter(|x| x.0 > root.len()) {
                crumbs.push((folder[..i].rsplit('/').next().unwrap().to_string(), folder[..i].to_string()));
            }
        } else if let Some(o) = &self.open {
            let root = if self.prefs.full_paths { o.project.root.to_string_lossy().into_owned() } else { o.project.name.clone() };
            crumbs.push((root, String::new()));
            for (i, _) in folder.match_indices('/').chain((!folder.is_empty()).then_some((folder.len(), ""))) {
                crumbs.push((folder[..i].rsplit('/').next().unwrap().to_string(), folder[..i].to_string()));
            }
        }
        let last = crumbs.len().saturating_sub(1);
        let crumbs: Vec<_> = crumbs.into_iter().enumerate().flat_map(|(i, (name, rel))| {
            let slash = (i > 0).then(|| div().flex_none().text_color(rgb(t.mute)).child(if self.prefs.full_paths || base.is_some() { "\\" } else { "/" }).into_any_element());
            let link = ((!outside(&rel) || self.can_link(&rel)) && coll_of(&rel).is_none()).then(|| rel.clone());
            let part = div().id(("crumb", i)).relative().children(self.zone(&rel, cx)).min_w(s(12.0)).child(text(name)).text_color(rgb(if i == last { t.strong } else { t.dim })).cursor_pointer()
                .hover(|x| x.text_color(rgb(t.strong)))
                .when(i == last, |d| d.flex_none().max_w_full().font_weight(FontWeight::SEMIBOLD))
                .on_mouse_down(MouseButton::Middle, self.middle(Middle::Folder(rel.clone()), cx))
                .when_some(link, |d, rel| d.on_mouse_down(MouseButton::Left, cx.listener(move |m, e: &MouseDownEvent, _, _| m.link_press = Some((e.position, rel.clone())))))
                .on_click(cx.listener(move |m, _, _, cx| m.go(rel.clone(), cx)));
            slash.into_iter().chain([part.into_any_element()])
        }).collect();
        let path = div().flex_1().min_w_0().h(s(24.0)).flex().items_center().gap(s(3.0)).px(s(8.0)).rounded(s(t.r_button)).bg(rgb(t.field)).text_size(s(t.size_list))
            .child(div().flex_1().min_w_0().flex().items_center().gap(s(3.0)).overflow_hidden().children(crumbs))
            .on_mouse_down(MouseButton::Left, cx.listener(|m, e: &MouseDownEvent, _, _| m.hold_pane(e.position)))
            .on_mouse_down(MouseButton::Right, cx.listener(|m, e: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                m.open_context(On::Path, vec![], e.position, w, cx)
            }));
        div().flex_none().px(s(6.0)).py(s(4.0)).bg(rgb(t.band)).rounded_t(s(t.r_pane)).border_t(s(2.0))
            .border_color(rgb(if active && !t.frame { t.accent } else { t.band }))
            .child(self.tools(p, width, path, cx))
    }

    fn bottom_bar(&self, p: usize, width: f32, cx: &mut Context<Self>) -> Div {
        let t = th();
        let n = listing::thousands(self.tabs.pane(p).count() as u64);
        let mut left = if self.tabs.pane(p).narrowed() { format!("{n} 件が一致") } else { format!("{n} 個の項目") };
        if !self.tabs.pane(p).selected.is_empty() {
            left += &format!("（{}）", self.tabs.pane(p).selection_text());
        }
        div()
            .flex_none()
            .h(s(30.0))
            .flex()
            .items_center()
            .gap(s(10.0))
            .px(s(10.0))
            .bg(rgb(t.band))
            .rounded_b(s(t.r_pane))
            .border_t_1()
            .border_color(rgb(t.edge))
            .text_size(s(t.size_small))
            .quiet(t.faint)
            .child(text(left).flex_1().min_w_0())
            .children(self.low_tools(p, width, cx))
    }
}
