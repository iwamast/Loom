//! The file pane: toolbar, filters, tiles or list, and the bar below.
use super::details::kind_name;
use super::context::On;
use super::places::{coll_of, shades};
use super::frame::{Drag, button, icon_button, text, tip};
use super::*;
use clio_catalog::SortKey;

const PAD: f32 = 8.0;
const GAP: f32 = 6.0;
/// Below the picture: strip, name and one more line.
const LABEL_H: f32 = 43.0;
/// One more line for the folder a search result is in.
const PLACE_H: f32 = 14.0;
const SLIDER_W: f32 = 90.0;
/// Pictures up to this size (in device pixels) use the small version of a thumbnail.
const SMALL: f32 = 128.0;

fn kind_color(e: &Entry) -> u32 {
    let t = th();
    match e.kind {
        Kind::Dir => t.pane,
        Kind::Image => t.texture,
        Kind::Mesh => t.mesh,
        Kind::Other => [t.hda, t.sbsar, t.other][filter::kind_of(e).map_or(2, |k| k - 2)],
    }
}

fn summary(e: &Entry) -> String {
    match (e.meta.width, e.meta.height, e.meta.triangles) {
        (Some(w), Some(h), _) => format!("{w} × {h}"),
        (_, _, Some(t)) => format!("{} 三角形", listing::thousands(t)),
        _ => String::new(),
    }
}

/// The folder a file is in. Of long paths the end is shown, where they differ most.
fn place(rel: &str) -> Div {
    let dir = rel.rsplit_once('/').map_or("", |(d, _)| d);
    div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis_start().child(if outside(rel) { dir.replace('/', "\\") } else { format!("/{dir}") })
}

/// Columns of the list that there is room for.
struct Fit {
    place: bool,
    tags: bool,
    dims: bool,
    kind: bool,
    time: bool,
}

/// The picture of a folder, `w` pixels wide.
fn folder(w: f32, colors: [u32; 4]) -> Div {
    let [a, b, c, d] = colors;
    let r = px(w * 0.05);
    div().w(px(w)).h(px(w * 0.74)).relative()
        .child(div().absolute().top_0().left(px(w * 0.02)).w(px(w * 0.42)).h(px(w * 0.2)).rounded_t(r).bg(shade(c, d)))
        .child(div().absolute().top(px(w * 0.09)).left(px(w * 0.02)).w(px(w * 0.96)).h(px(w * 0.2)).rounded_t(r).bg(shade(c, d)))
        .child(div().absolute().top(px(w * 0.18)).left(px(w * 0.02)).w(px(w * 0.96)).h(px(w * 0.54)).rounded(r).bg(shade(a, b)))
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
    pub(super) fn picture(&mut self, e: &Entry, size: f32, scale: f32) -> AnyElement {
        if e.thumb == ThumbState::Ready {
            if let Some(i) = self.images.get((e.key, size * scale > SMALL)) {
                return img(i).size_full().object_fit(ObjectFit::Contain).into_any_element();
            }
        }
        let t = th();
        let small = size < 40.0;
        let center = div().size_full().flex().items_center().justify_center();
        if e.kind == Kind::Dir {
            return if small { center.child(icon("folder", 15.0, self.tint(&e.rel))) } else { center.child(folder((size * 0.78).min(220.0), self.folders.color(&e.rel).map_or(t.folder, shades))) }.into_any_element();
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
            m.press_item(&r, e, cx)
        }))
        .on_mouse_down(MouseButton::Right, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
            cx.stop_propagation();
            m.context_on_item(&r2, e.position, w, cx)
        }))
        .relative()
        .when(self.is_cut(rel), |d| d.opacity(0.5))
        .children(mark)
        .children(zone)
    }

    /// Asks for pictures of what is on screen in all panes, then one screen further in both directions.
    pub(super) fn request(&mut self, window: &mut Window) {
        let asks = std::mem::take(&mut self.asks);
        let Some(o) = &self.open else { return };
        let (mut near, mut far, mut seen, mut missing) = (vec![], vec![], vec![], 0);
        // Pictures of folders outside are made for what is on screen only.
        let mut away: Vec<&Entry> = vec![];
        let want = |e: &Entry, big| Want { id: (e.key, big), path: o.project.thumb_of(e), rel: e.rel.clone() };
        // The details panel shows its own, larger picture.
        if let Some(e) = self.tabs.cur().anchor.as_ref().filter(|_| self.layout.details_open).and_then(|a| self.entry(a)) {
            if e.thumb == ThumbState::Ready {
                near.push(want(e, true));
            }
        }
        for (v, (vis, size)) in self.tabs.tab().panes.iter().zip(asks).filter_map(|(v, a)| Some((v, a?))) {
            let big = size * window.scale_factor() > SMALL;
            let (n, len) = (v.items.len(), vis.len());
            let vis = vis.start.min(n)..vis.end.min(n);
            seen.extend_from_slice(&v.items[vis.clone()]);
            for e in v.items[vis.clone()].iter().filter_map(|r| self.entry(r)) {
                if e.thumb == ThumbState::Pending {
                    missing += 1;
                    if outside(&e.rel) {
                        away.push(e);
                    }
                } else if e.thumb == ThumbState::Ready && !self.images.has((e.key, big)) {
                    missing += 1;
                    near.push(want(e, big));
                }
            }
            for i in (vis.end..(vis.end + len).min(n)).chain(vis.start.saturating_sub(len)..vis.start) {
                if let Some(e) = self.entry(&v.items[i]).filter(|e| e.thumb == ThumbState::Ready) {
                    far.push(want(e, big));
                }
            }
        }
        for e in self.shelf_files() {
            if e.thumb == ThumbState::Pending {
                seen.push(e.rel.clone());
            } else if e.thumb == ThumbState::Ready && !self.images.has((e.key, false)) {
                near.push(want(e, false));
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
        if missing == 0 && self.loaded && !self.ready_logged {
            self.ready_logged = true;
            window.on_next_frame(move |_, _| log(|| format!("ready: {n} items on screen")));
        }
    }

    fn tile_rows(&mut self, p: usize, rows: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<Div> {
        let t = th();
        let ((cols, w), n, scale) = (self.grid(p, window), self.tabs.pane(p).items.len(), window.scale_factor());
        let side = w - 4.0;
        let px_side = f32::from(s(side));
        let flat = self.tabs.pane(p).flat();
        let label_h = LABEL_H + if flat { PLACE_H } else { 0.0 };
        // The list asks for one row to measure it before it asks for what is on screen: the last call counts.
        self.asks[p] = Some((rows.start * cols..rows.end * cols, px_side));
        rows.map(|r| {
            let mut row = div().flex().h(s(w + label_h + GAP)).pl(s(PAD)).pt(s(GAP)).gap(s(GAP));
            for i in r * cols..((r + 1) * cols).min(n) {
                let Some(e) = self.entry(&self.tabs.pane(p).items[i]).cloned() else { continue };
                let (dir, on) = (e.kind == Kind::Dir, self.tabs.pane(p).selected.contains(&e.rel));
                let pic = self.picture(&e, px_side, scale);
                let more = if dir { String::new() } else { [e.ext().to_uppercase(), summary(&e)].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("  ") };
                let ring = if on { t.accent } else if dir { t.pane } else { t.raised };
                let name = self.rename_box(self.tabs.pane(p).id, &e.rel)
                    .unwrap_or_else(|| text(e.name().to_string()).text_size(s(t.size_list)).font_weight(FontWeight::MEDIUM).text_color(rgb(t.item)).when(dir, |d| d.text_center()));
                let label = div().px(s(6.0)).pt(s(4.0)).child(name)
                    .child(text(more).text_size(s(t.size_tiny)).text_color(rgb(t.faint)))
                    .when(flat, |d| d.child(place(&e.rel).text_size(s(t.size_tiny)).text_color(rgb(t.faint))));
                row = row.child(
                    self.item(p, &e, i, cx)
                        .w(s(w))
                        .h(s(w + label_h))
                        .relative()
                        .overflow_hidden()
                        .rounded(s(t.r_button))
                        .border(s(2.0))
                        .border_color(rgb(ring))
                        .bg(rgb(if dir && !on { t.pane } else if on { t.selected } else { t.raised }))
                        .when(!on, |d| d.hover(|x| x.bg(rgb(t.hover)).border_color(rgb(t.hover))))
                        .child(div().size(s(side)).when(!dir, |d| d.bg(rgb(t.thumb))).child(pic))
                        .when(!dir, |d| d.child(div().h(s(3.0)).w_full().bg(rgb(kind_color(&e)))))
                        .child(label)
                        .children(self.badges(&e)),
                );
            }
            row
        })
        .collect()
    }

    fn columns_that_fit(&self, p: usize, window: &Window) -> Fit {
        let all = self.pane_width(p, window);
        let place = self.tabs.pane(p).flat() && all > 480.0;
        let w = all - if place { 140.0 } else { 0.0 };
        Fit { place, tags: w > 720.0, dims: w > 580.0, kind: w > 460.0, time: w > 330.0 }
    }

    fn list_head(&self, p: usize, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let fit = self.columns_that_fit(p, window);
        let cell = |key: SortKey, name: &'static str, cx: &mut Context<Self>| {
            let mark = match (self.tabs.pane(p).p.sort == key, self.tabs.pane(p).p.descending) {
                (false, _) => "",
                (true, false) => " ▴",
                (true, true) => " ▾",
            };
            div().id(name).h_full().flex().items_center().cursor_pointer().hover(|x| x.text_color(rgb(t.item))).tooltip(tip("クリックで並べ替え（もう一度で逆順）")).child(text(format!("{name}{mark}"))).on_click(cx.listener(move |m, _, _, cx| m.sort_by(key, cx)))
        };
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(s(8.0))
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
            .child(cell(SortKey::Name, "名前", cx).flex_1().min_w_0())
            .when(fit.place, |d| d.child(text("場所").w(s(132.0)).flex_none()))
            .when(fit.tags, |d| d.child(text("タグ").w(s(110.0)).flex_none()))
            .when(fit.dims, |d| d.child(cell(SortKey::Resolution, "解像度", cx).w(s(110.0)).flex_none()))
            .when(fit.kind, |d| d.child(cell(SortKey::Type, "種類", cx).w(s(76.0)).flex_none()))
            .when(fit.time, |d| d.child(cell(SortKey::Modified, "更新日時", cx).w(s(116.0)).flex_none()))
            .child(cell(SortKey::Size, "サイズ", cx).w(s(64.0)).flex_none().justify_end())
    }

    fn list_rows(&mut self, p: usize, rows: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let t = th();
        let icon_size = t.list_row - 6.0;
        self.asks[p] = Some((rows.clone(), f32::from(s(icon_size))));
        let (scale, fit, flat) = (window.scale_factor(), self.columns_that_fit(p, window), self.tabs.pane(p).flat());
        rows.filter_map(|i| {
            let e = self.entry(&self.tabs.pane(p).items[i]).cloned()?;
            let (dir, on) = (e.kind == Kind::Dir, self.tabs.pane(p).selected.contains(&e.rel));
            let pic = self.picture(&e, f32::from(s(icon_size)), scale);
            let (size, time) = if dir { Default::default() } else { (listing::file_size(e.size), local_time(e.mtime)) };
            let dim = |x: String, w: f32| text(x).w(s(w)).flex_none().text_color(rgb(t.dim));
            let mono = |x: String, w: f32| dim(x, w).font(t.mono.clone()).text_size(s(t.size_small));
            let kind = if dir { kind_name(&e) } else { e.ext().to_uppercase() };
            Some(
                self.item(p, &e, i, cx)
                    .w_full()
                    .h(s(t.list_row))
                    .px(s(12.0))
                    .flex()
                    .items_center()
                    .gap(s(8.0))
                    .text_size(s(t.size_list))
                    .text_color(rgb(t.item))
                    .when(on, |d| d.bg(rgb(t.selected)))
                    .when(!on, |d| d.hover(|x| x.bg(rgb(t.band))))
                    .child(
                        div().flex_1().min_w_0().flex().items_center().gap(s(8.0)).child(div().flex_none().size(s(icon_size)).child(pic))
                            .child(self.rename_box(self.tabs.pane(p).id, &e.rel).unwrap_or_else(|| text(e.name().to_string()).min_w_0()))
                            .when(flat && !fit.place, |d| d.child(place(&e.rel).flex_1().text_size(s(t.size_small)).text_color(rgb(t.faint))))
                            .when(self.marks.is_favorite(&e.rel), |d| d.child(icon("star-on", 11.0, t.warn)))
                            .when(e.online, |d| d.child(icon("cloud", 12.0, t.dim))),
                    )
                    .when(fit.place, |d| d.child(place(&e.rel).w(s(132.0)).flex_none().text_color(rgb(t.dim))))
                    .when(fit.tags, |d| d.child(dim(self.marks.tags(&e.rel).collect::<Vec<_>>().join(", "), 110.0)))
                    .when(fit.dims, |d| d.child(dim(summary(&e), 110.0)))
                    .when(fit.kind, |d| d.child(dim(kind, 76.0)))
                    .when(fit.time, |d| d.child(mono(time, 116.0)))
                    .child(mono(size, 64.0).text_right()),
            )
        })
        .collect()
    }

    /// In place of the panes while no project is open.
    pub(super) fn welcome(&self, cx: &mut Context<Self>) -> Div {
        let hint = if self.opening > 0 && self.error.is_none() { "開いています…" } else { "プロジェクトのフォルダを選んでください" };
        div().size_full().flex().flex_col().gap(s(12.0)).items_center().justify_center().bg(rgb(th().pane)).text_color(rgb(th().dim)).child(hint)
            .child(button("pick", "フォルダを開く…").on_click(cx.listener(|m, _, w, cx| m.pick_folder(w, cx))))
    }

    pub(super) fn pane(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = th();
        let (w, h) = self.pane_size(i, window);
        let pane = div().id(("pane", self.tabs.pane(i).id)).flex_none().w(s(w)).h(s(h)).flex().flex_col().bg(rgb(t.pane)).border_1().border_color(rgb(t.pane_edge)).rounded(s(t.r_pane)).overflow_hidden()
            // Before anything inside reacts to the click.
            .capture_any_mouse_down(cx.listener(move |m, _, _, cx| m.activate(i, cx)));
        let at = self.pane_at[i].clone();
        let folder = self.tabs.pane(i).p.folder.clone();
        let files = div().flex_1().min_h_0().relative().child(canvas(move |b, _, _| at.set(b), |_, _, _, _| {}).absolute().size_full()).children(self.zone(&folder, cx));
        let files = if self.tabs.pane(i).items.is_empty() {
            let hint = match (self.loaded, self.tabs.pane(i).filter.active()) {
                (false, _) => "読み込み中…",
                (true, true) => "条件に合うファイルがありません",
                (true, false) => match coll_of(&folder) {
                    Some(c) if self.is_auto(c) => "いま、条件に合うファイルはありません",
                    Some(_) => "まだ何も入っていません。ファイルをドラッグするか、右クリックの「コレクションに追加…」で入れられます",
                    None => "このフォルダは空です",
                },
            };
            let (hint, again) = self.outside_hint(i, cx).unwrap_or((hint.into(), None));
            let clear = self.tabs.pane(i).filter.active().then(|| button("clear2", "条件をクリア").on_click(cx.listener(|m, _, _, cx| m.clear_filter(cx))));
            files.flex().flex_col().gap(s(12.0)).items_center().justify_center().text_color(rgb(t.dim)).child(div().px(s(16.0)).text_center().child(hint)).children(again).children(clear)
        } else {
            match self.tabs.pane(i).p.view {
                ViewMode::Tile => {
                    let rows = self.tabs.pane(i).items.len().div_ceil(self.grid(i, window).0);
                    files.child(uniform_list("tiles", rows, cx.processor(move |m, r, w, cx| m.tile_rows(i, r, w, cx))).track_scroll(&self.tabs.pane(i).scroll).size_full())
                }
                ViewMode::List => files.flex().flex_col().child(self.list_head(i, window, cx)).child(
                    div().flex_1().min_h_0().child(uniform_list("list", self.tabs.pane(i).items.len(), cx.processor(move |m, r, w, cx| m.list_rows(i, r, w, cx))).track_scroll(&self.tabs.pane(i).scroll).size_full()),
                ),
            }
        };
        let files = files.on_mouse_down(MouseButton::Left, cx.listener(|m, _, _, cx| {
            m.tabs.cur_mut().selected.clear();
            cx.notify();
        }))
        .on_mouse_down(MouseButton::Right, cx.listener(|m, e: &MouseDownEvent, w, cx| {
            m.tabs.cur_mut().selected.clear();
            m.open_context(On::Blank, vec![], e.position, w, cx);
        }));
        pane.child(self.toolbar(i, w, cx)).children(self.place_bar(i, cx)).children(self.tabs.pane(i).filters_open.then(|| self.filter_bar(i, cx))).child(files.children(self.form_panel(i, w - 2.0, window, cx))).child(self.bottom_bar(i, w, cx))
    }

    fn toolbar(&self, p: usize, width: f32, cx: &mut Context<Self>) -> Div {
        let t = th();
        let tab = self.tabs.tab();
        let (two, active) = (tab.panes.len() > 1, tab.at == p);
        // With little room some things shrink, and then the buttons get a row of their own.
        let (short, rows) = (width < 500.0, width < 370.0);
        let folder = &self.tabs.pane(p).p.folder;
        let here = self.marks.is_favorite(folder);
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
            let slash = (i > 0).then(|| div().flex_none().text_color(rgb(0x6a6a6a)).child(if self.prefs.full_paths || base.is_some() { "\\" } else { "/" }).into_any_element());
            let part = div().id(("crumb", i)).relative().children(self.zone(&rel, cx)).min_w(s(12.0)).child(text(name)).text_color(rgb(if i == last { t.strong } else { t.dim })).cursor_pointer()
                .hover(|x| x.text_color(rgb(t.strong)))
                .when(i == last, |d| d.flex_none().max_w_full().font_weight(FontWeight::SEMIBOLD))
                .on_click(cx.listener(move |m, _, _, cx| m.go(rel.clone(), cx)));
            slash.into_iter().chain([part.into_any_element()])
        }).collect();
        let n = self.tabs.pane(p).filter.count();
        let filter = icon_button("filters", "filter", "フィルタを出す／隠す", self.tabs.pane(p).filters_open)
            .when(n > 0, |b| b.w_auto().px(s(4.0)).gap(s(3.0)).child(
                div().min_w(s(14.0)).h(s(14.0)).px(s(3.0)).rounded(s(7.0)).bg(rgb(t.accent)).text_color(rgb(t.on_accent)).text_size(s(t.size_tiny)).line_height(s(14.0)).text_center().child(n.to_string()),
            ))
            .on_click(cx.listener(|m, _, _, cx| {
                let v = m.tabs.cur_mut();
                v.filters_open = !v.filters_open;
                m.count_kinds(m.tabs.tab().at);
                cx.notify();
            }));
        let step = |id: &'static str, help: &'static str, can: bool| icon_button(id, id, help, false).when(!can, |b| b.opacity(0.35));
        let ways = div().flex_none().flex().gap(s(2.0))
            .child(step("back", "戻る（Alt+←）", self.can_travel(p, true)).on_click(cx.listener(|m, _, _, cx| m.travel(true, cx))))
            .child(step("forward", "進む（Alt+→）", self.can_travel(p, false)).on_click(cx.listener(|m, _, _, cx| m.travel(false, cx))))
            .child(step("up", "上のフォルダへ（Alt+↑）", self.can_go_up(folder)).on_click(cx.listener(|m, _, _, cx| m.up(cx))));
        let path = div().flex_1().min_w_0().h(s(24.0)).flex().items_center().gap(s(3.0)).px(s(8.0)).rounded(s(t.r_button)).bg(rgb(t.field)).text_size(s(t.size_list))
            .child(div().flex_1().min_w_0().flex().items_center().gap(s(3.0)).overflow_hidden().children(crumbs))
            .on_mouse_down(MouseButton::Right, cx.listener(|m, e: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                m.open_context(On::Path, vec![], e.position, w, cx)
            }));
        let star = (!folder.is_empty() && coll_of(folder).is_none() && !outside(folder)).then(|| {
            icon_button("star", if here { "star-on" } else { "star" }, if here { "このフォルダをお気に入りから外す" } else { "このフォルダをお気に入りに追加" }, false)
                .on_click(cx.listener(|m, _, _, cx| m.toggle_folder_favorite(cx)))
        });
        let split = |vertical: bool, cx: &mut Context<Self>| {
            let (name, help) = if vertical { ("split-v", "上下に分割") } else { ("split-h", "左右に分割") };
            icon_button(name, name, help, two && tab.vertical == vertical).on_click(cx.listener(move |m, _, _, cx| m.split(vertical, cx)))
        };
        let buttons = div().flex_none().flex().items_center().justify_end().gap(s(4.0))
            .children(star)
            .child(filter)
            .child(self.sort_menu(p, short, cx))
            .child(div().w(px(1.0)).h(s(16.0)).bg(rgb(t.raised_edge)))
            .child(split(false, cx))
            .child(split(true, cx))
            .when(two, |d| d.child(icon_button("close-pane", "close", "このペインを閉じる", false).on_click(cx.listener(|m, _, _, cx| m.close_pane(cx)))));
        let bar = div().flex_none().flex().gap(s(4.0)).px(s(6.0)).py(s(4.0)).bg(rgb(t.band)).rounded_t(s(t.r_pane)).border_t(s(2.0))
            .border_color(rgb(if active { t.accent } else { t.band }));
        let first = div().flex_1().min_w_0().flex().items_center().gap(s(4.0)).child(ways).child(path);
        if rows { bar.flex_col().child(div().flex().child(first)).child(buttons) } else { bar.child(first).child(buttons) }
    }

    fn bottom_bar(&self, p: usize, width: f32, cx: &mut Context<Self>) -> Div {
        let t = th();
        let n = listing::thousands(self.tabs.pane(p).items.len() as u64);
        let mut left = if self.tabs.pane(p).filter.active() { format!("{n} 件が一致") } else { format!("{n} 個の項目") };
        if !self.tabs.pane(p).selected.is_empty() {
            left += &format!("（{} 個を選択）", listing::thousands(self.tabs.pane(p).selected.len() as u64));
        }
        let tile = self.tabs.pane(p).p.view == ViewMode::Tile;
        let view = |id: &'static str, help: &'static str, v: ViewMode, on: bool, cx: &mut Context<Self>| {
            icon_button(id, id, help, on).on_click(cx.listener(move |m, _, _, cx| {
                m.tabs.cur_mut().p.view = v;
                m.tabs.cur().to_top();
                cx.notify();
            }))
        };
        let at = (self.tabs.pane(p).p.tile_size - MIN_TILE) / (MAX_TILE - MIN_TILE) * (SLIDER_W - 10.0);
        let track = self.tabs.pane(p).slider.clone();
        let slider = div()
            .id("slider")
            .w(s(SLIDER_W))
            .h(s(24.0))
            .flex_none()
            .relative()
            .cursor_pointer()
            .child(canvas(move |b, _, _| track.set(b), |_, _, _, _| {}).absolute().size_full())
            .child(div().absolute().top(s(11.0)).w_full().h(s(3.0)).rounded(px(2.0)).bg(rgb(t.raised_edge)))
            .child(div().absolute().top(s(11.0)).w(s(at + 5.0)).h(s(3.0)).rounded(px(2.0)).bg(rgb(t.accent)))
            .child(div().absolute().top(s(7.0)).left(s(at)).size(s(10.0)).rounded(s(5.0)).bg(rgb(t.accent)))
            .on_mouse_down(MouseButton::Left, cx.listener(|m, e: &MouseDownEvent, _, cx| {
                m.drag = Some(Drag::Slider);
                m.slide(e.position.x, cx);
            }));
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
            .text_color(rgb(t.faint))
            .child(text(left).flex_1().min_w_0())
            .child(
                div().flex_none().flex().gap(s(2.0)).child(view("grid", "タイル表示", ViewMode::Tile, tile, cx)).child(view("list", "リスト表示", ViewMode::List, !tile, cx)),
            )
            .when(tile && width > 280.0, |d| {
                d.child(div().w(px(1.0)).h(s(14.0)).bg(rgb(t.raised_edge)))
                    .child(div().flex_none().flex().items_center().gap(s(6.0)).child(icon("small", 10.0, t.dim)).child(slider).child(icon("large", 15.0, t.dim)))
            })
    }
}
