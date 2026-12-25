//! The file pane: toolbar, filters, tiles or list, and the bar below.
use super::details::kind_name;
use super::frame::{Drag, button, icon_button, text, tip};
use super::*;
use clio_catalog::SortKey;

const PAD: f32 = 8.0;
const GAP: f32 = 6.0;
/// Below the picture: strip, name and one more line.
const LABEL_H: f32 = 43.0;
const SLIDER_W: f32 = 90.0;
/// Pictures up to this size (in device pixels) use the small version of a thumbnail.
const SMALL: f32 = 128.0;

fn kind_color(e: &Entry) -> u32 {
    let t = th();
    match e.kind {
        Kind::Dir => t.pane,
        Kind::Image => t.texture,
        Kind::Mesh => t.mesh,
        Kind::Other => match e.ext().to_lowercase().as_str() {
            "hda" | "hdanc" | "hdalc" | "otl" => t.hda,
            "sbsar" | "sbs" => t.sbsar,
            _ => t.other,
        },
    }
}

fn summary(e: &Entry) -> String {
    match (e.meta.width, e.meta.height, e.meta.triangles) {
        (Some(w), Some(h), _) => format!("{w} × {h}"),
        (_, _, Some(t)) => format!("{} 三角形", listing::thousands(t)),
        _ => String::new(),
    }
}

/// The picture of a folder, `w` pixels wide.
fn folder(w: f32) -> Div {
    let t = th();
    let [a, b, c, d] = t.folder;
    let r = px(w * 0.05);
    div().w(px(w)).h(px(w * 0.74)).relative()
        .child(div().absolute().top_0().left(px(w * 0.02)).w(px(w * 0.42)).h(px(w * 0.2)).rounded_t(r).bg(shade(c, d)))
        .child(div().absolute().top(px(w * 0.09)).left(px(w * 0.02)).w(px(w * 0.96)).h(px(w * 0.2)).rounded_t(r).bg(shade(c, d)))
        .child(div().absolute().top(px(w * 0.18)).left(px(w * 0.02)).w(px(w * 0.96)).h(px(w * 0.54)).rounded(r).bg(shade(a, b)))
}

impl Main {
    /// Tiles in a row, and their width: they share the row evenly.
    fn grid(&self, window: &Window) -> (usize, f32) {
        let w = self.pane_width(window) - 2.0 * PAD;
        let n = (((w + GAP) / (self.prefs.tile_size + GAP)) as usize).max(1);
        (n, ((w - (n - 1) as f32 * GAP) / n as f32).floor())
    }

    pub(super) fn columns(&self, window: &Window) -> usize {
        self.grid(window).0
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
            return if small { center.child(icon("folder", 15.0, t.folder[0])) } else { center.child(folder((size * 0.78).min(220.0))) }.into_any_element();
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

    fn item(&self, rel: &str, id: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let r = rel.to_string();
        div().id(id).flex_none().on_mouse_down(MouseButton::Left, cx.listener(move |m, e, w, cx| {
            cx.stop_propagation();
            w.focus(&m.focus, cx);
            m.press_item(&r, e, cx)
        }))
    }

    /// Asks for pictures of what is on screen, then one screen further in both directions.
    fn request(&mut self, vis: Range<usize>, size: f32, window: &mut Window) {
        let Some(o) = &self.open else { return };
        let big = size * window.scale_factor() > SMALL;
        let (n, len) = (self.items.len(), vis.len());
        let around = (vis.end..(vis.end + len).min(n)).chain(vis.start.saturating_sub(len)..vis.start);
        let (mut want, mut missing) = (vec![], 0);
        // The details panel shows its own, larger picture.
        if let Some(e) = self.anchor.as_ref().filter(|_| self.layout.details_open).and_then(|a| self.entries.get(a)) {
            if e.thumb == ThumbState::Ready {
                want.push(Want { id: (e.key, true), path: o.project.thumb_path(e.key), rel: e.rel.clone() });
            }
        }
        for i in vis.clone().chain(around) {
            let Some(e) = self.entries.get(&self.items[i]) else { continue };
            let id = (e.key, big);
            if e.thumb == ThumbState::Ready && !self.images.has(id) {
                missing += vis.contains(&i) as usize;
                want.push(Want { id, path: o.project.thumb_path(e.key), rel: e.rel.clone() });
            } else if e.thumb == ThumbState::Pending && vis.contains(&i) {
                missing += 1;
            }
        }
        self.images.frame(want, window);
        if self.sent_visible != self.items[vis.clone()] {
            self.sent_visible = self.items[vis.clone()].to_vec();
            o.engine.set_visible(self.sent_visible.clone());
        }
        if missing == 0 && self.loaded && !self.ready_logged {
            self.ready_logged = true;
            window.on_next_frame(move |_, _| log(|| format!("ready: {} items on screen", vis.len())));
        }
    }

    fn tile_rows(&mut self, rows: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<Div> {
        let t = th();
        let ((cols, w), n, scale) = (self.grid(window), self.items.len(), window.scale_factor());
        let side = w - 4.0;
        let px_side = f32::from(s(side));
        // The list also asks for a single row just to measure it: that is not what is on screen.
        if rows.len() > 1 || n <= cols {
            self.request((rows.start * cols).min(n)..(rows.end * cols).min(n), px_side, window);
        }
        rows.map(|r| {
            let mut row = div().flex().h(s(w + LABEL_H + GAP)).pl(s(PAD)).pt(s(GAP)).gap(s(GAP));
            for i in r * cols..((r + 1) * cols).min(n) {
                let Some(e) = self.entries.get(&self.items[i]).cloned() else { continue };
                let (dir, on) = (e.kind == Kind::Dir, self.selected.contains(&e.rel));
                let pic = self.picture(&e, px_side, scale);
                let more = if dir { String::new() } else { [e.ext().to_uppercase(), summary(&e)].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("  ") };
                let ring = if on { t.accent } else if dir { t.pane } else { t.raised };
                let label = div().px(s(6.0)).pt(s(4.0))
                    .child(text(e.name().to_string()).text_size(s(t.size_list)).font_weight(FontWeight::MEDIUM).text_color(rgb(t.item)).when(dir, |d| d.text_center()))
                    .child(text(more).text_size(s(t.size_tiny)).text_color(rgb(t.faint)));
                row = row.child(
                    self.item(&e.rel, i, cx)
                        .w(s(w))
                        .h(s(w + LABEL_H))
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
                        .children(self.badges(&e.rel)),
                );
            }
            row
        })
        .collect()
    }

    /// Optional columns that fit: tags and dimensions.
    fn wide(&self, window: &Window) -> (bool, bool) {
        let w = self.pane_width(window) - if self.flat() { 140.0 } else { 0.0 };
        (w > 720.0, w > 580.0)
    }

    fn list_head(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let (tags, dims) = self.wide(window);
        let cell = |key: SortKey, name: &'static str, cx: &mut Context<Self>| {
            let mark = match (self.prefs.sort == key, self.prefs.descending) {
                (false, _) => "",
                (true, false) => " ▴",
                (true, true) => " ▾",
            };
            div().id(name).cursor_pointer().hover(|x| x.text_color(rgb(t.item))).child(text(format!("{name}{mark}"))).on_click(cx.listener(move |m, _, _, cx| m.sort_by(key, cx)))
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
            .when(self.flat(), |d| d.child(text("場所").w(s(132.0)).flex_none()))
            .when(tags, |d| d.child(text("タグ").w(s(110.0)).flex_none()))
            .when(dims, |d| d.child(cell(SortKey::Resolution, "解像度", cx).w(s(110.0)).flex_none()))
            .child(cell(SortKey::Type, "種類", cx).w(s(76.0)).flex_none())
            .child(cell(SortKey::Modified, "更新日時", cx).w(s(116.0)).flex_none())
            .child(cell(SortKey::Size, "サイズ", cx).w(s(64.0)).flex_none().text_right())
    }

    fn list_rows(&mut self, rows: Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let t = th();
        let icon_size = t.list_row - 6.0;
        if rows.len() > 1 || self.items.len() <= 1 {
            self.request(rows.clone(), f32::from(s(icon_size)), window);
        }
        let (scale, (tags, dims), flat) = (window.scale_factor(), self.wide(window), self.flat());
        rows.filter_map(|i| {
            let e = self.entries.get(&self.items[i]).cloned()?;
            let (dir, on) = (e.kind == Kind::Dir, self.selected.contains(&e.rel));
            let pic = self.picture(&e, f32::from(s(icon_size)), scale);
            let (size, time) = if dir { Default::default() } else { (listing::file_size(e.size), local_time(e.mtime)) };
            let dim = |x: String, w: f32| text(x).w(s(w)).flex_none().text_color(rgb(t.dim));
            let mono = |x: String, w: f32| dim(x, w).font(t.mono.clone()).text_size(s(t.size_small));
            let kind = if dir { kind_name(&e) } else { e.ext().to_uppercase() };
            Some(
                self.item(&e.rel, i, cx)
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
                        div().flex_1().min_w_0().flex().items_center().gap(s(8.0)).child(div().flex_none().size(s(icon_size)).child(pic)).child(text(e.name().to_string()).min_w_0())
                            .when(self.marks.is_favorite(&e.rel), |d| d.child(icon("star-on", 11.0, t.warn))),
                    )
                    .when(flat, |d| d.child(dim(format!("/{}", e.rel.rsplit_once('/').map_or("", |(d, _)| d)), 132.0)))
                    .when(tags, |d| d.child(dim(self.marks.tags(&e.rel).collect::<Vec<_>>().join(", "), 110.0)))
                    .when(dims, |d| d.child(dim(summary(&e), 110.0)))
                    .child(dim(kind, 76.0))
                    .child(mono(time, 116.0))
                    .child(mono(size, 64.0).text_right()),
            )
        })
        .collect()
    }

    pub(super) fn pane(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let pane = div().size_full().min_h_0().flex().flex_col().bg(rgb(t.pane)).border_1().border_color(rgb(t.pane_edge)).rounded(s(t.r_pane)).overflow_hidden();
        if self.open.is_none() {
            let hint = if self.opening > 0 && self.error.is_none() { "開いています…" } else { "プロジェクトのフォルダを選んでください" };
            return pane.gap(s(12.0)).items_center().justify_center().text_color(rgb(t.dim)).child(hint)
                .child(button("pick", "フォルダを開く…").on_click(cx.listener(|m, _, w, cx| m.pick_folder(w, cx))));
        }
        let files = div().flex_1().min_h_0();
        let files = if self.items.is_empty() {
            let hint = match (self.loaded, self.filter.active()) {
                (false, _) => "読み込み中…",
                (true, true) => "条件に合うファイルがありません",
                (true, false) => "このフォルダは空です",
            };
            let clear = self.filter.active().then(|| button("clear2", "条件をクリア").on_click(cx.listener(|m, _, _, cx| m.clear_filter(cx))));
            files.flex().flex_col().gap(s(12.0)).items_center().justify_center().text_color(rgb(t.dim)).child(hint).children(clear)
        } else {
            match self.prefs.view {
                ViewMode::Tile => {
                    let rows = self.items.len().div_ceil(self.columns(window));
                    files.child(uniform_list("tiles", rows, cx.processor(|m, r, w, cx| m.tile_rows(r, w, cx))).track_scroll(&self.scroll).size_full())
                }
                ViewMode::List => files.flex().flex_col().child(self.list_head(window, cx)).child(
                    div().flex_1().min_h_0().child(uniform_list("list", self.items.len(), cx.processor(|m, r, w, cx| m.list_rows(r, w, cx))).track_scroll(&self.scroll).size_full()),
                ),
            }
        };
        let files = files.on_mouse_down(MouseButton::Left, cx.listener(|m, _, _, cx| {
            m.selected.clear();
            cx.notify();
        }));
        pane.child(self.toolbar(cx)).children(self.layout.filters_open.then(|| self.filter_bar(cx))).child(files).child(self.bottom_bar(cx))
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        let t = th();
        let folder = &self.prefs.folder;
        let here = self.marks.is_favorite(folder);
        // The whole way down to this folder; every part leads there.
        let mut crumbs: Vec<(String, String)> = vec![];
        if let Some(o) = &self.open {
            let root = if self.prefs.full_paths { o.project.root.to_string_lossy().into_owned() } else { o.project.name.clone() };
            crumbs.push((root, String::new()));
            for (i, _) in folder.match_indices('/').chain((!folder.is_empty()).then_some((folder.len(), ""))) {
                crumbs.push((folder[..i].rsplit('/').next().unwrap().to_string(), folder[..i].to_string()));
            }
        }
        let last = crumbs.len().saturating_sub(1);
        let crumbs: Vec<_> = crumbs.into_iter().enumerate().flat_map(|(i, (name, rel))| {
            let slash = (i > 0).then(|| div().flex_none().text_color(rgb(0x6a6a6a)).child(if self.prefs.full_paths { "\\" } else { "/" }).into_any_element());
            let part = div().id(("crumb", i)).min_w(s(12.0)).child(text(name)).text_color(rgb(if i == last { t.strong } else { t.dim })).cursor_pointer()
                .hover(|x| x.text_color(rgb(t.strong)))
                .when(i == last, |d| d.flex_none().max_w_full().font_weight(FontWeight::SEMIBOLD))
                .on_click(cx.listener(move |m, _, _, cx| m.go(rel.clone(), cx)));
            slash.into_iter().chain([part.into_any_element()])
        }).collect();
        let (mode, help) = if self.prefs.full_paths { ("絶対", "絶対パスで表示中（クリックで相対パス）") } else { ("相対", "プロジェクトからの相対パスで表示中（クリックで絶対パス）") };
        let n = self.filter.count();
        let filter = icon_button("filters", "filter", "フィルタを出す／隠す", self.layout.filters_open)
            .when(n > 0, |b| b.w_auto().px(s(4.0)).gap(s(3.0)).child(
                div().min_w(s(14.0)).h(s(14.0)).px(s(3.0)).rounded(s(7.0)).bg(rgb(t.accent)).text_color(rgb(t.on_accent)).text_size(s(t.size_tiny)).line_height(s(14.0)).text_center().child(n.to_string()),
            ))
            .on_click(cx.listener(|m, _, _, cx| {
                m.layout.filters_open = !m.layout.filters_open;
                cx.notify();
            }));
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(s(4.0))
            .px(s(6.0))
            .py(s(4.0))
            .bg(rgb(t.band))
            .rounded_t(s(t.r_pane))
            .border_t(s(2.0))
            .border_color(rgb(t.accent))
            .child(icon_button("up", "up", "上のフォルダへ（Backspace）", false).when(folder.is_empty(), |b| b.opacity(0.4)).on_click(cx.listener(|m, _, _, cx| m.up(cx))))
            .child(
                div().flex_1().min_w_0().h(s(24.0)).flex().items_center().gap(s(3.0)).pl(s(8.0)).rounded(s(t.r_button)).bg(rgb(t.field)).text_size(s(t.size_list))
                    .child(div().flex_1().min_w_0().flex().items_center().gap(s(3.0)).overflow_hidden().children(crumbs))
                    .child(
                        div().id("mode").flex_none().h_full().px(s(6.0)).flex().items_center().text_size(s(t.size_small)).text_color(rgb(t.faint)).cursor_pointer()
                            .hover(|x| x.text_color(rgb(t.strong))).tooltip(tip(help)).child(mode)
                            .on_click(cx.listener(|m, _, _, cx| {
                                m.prefs.full_paths = !m.prefs.full_paths;
                                cx.notify();
                            })),
                    ),
            )
            .when(!folder.is_empty(), |d| {
                let b = icon_button("star", if here { "star-on" } else { "star" }, if here { "このフォルダをお気に入りから外す" } else { "このフォルダをお気に入りに追加" }, false);
                d.child(b.on_click(cx.listener(|m, _, _, cx| m.toggle_folder_favorite(cx))))
            })
            .child(filter)
            .child(self.sort_menu(cx))
    }

    fn bottom_bar(&self, cx: &mut Context<Self>) -> Div {
        let t = th();
        let n = listing::thousands(self.items.len() as u64);
        let mut left = if self.filter.active() { format!("{n} 件が一致") } else { format!("{n} 個の項目") };
        if !self.selected.is_empty() {
            left += &format!("（{} 個を選択）", listing::thousands(self.selected.len() as u64));
        }
        let tile = self.prefs.view == ViewMode::Tile;
        let view = |id: &'static str, help: &'static str, v: ViewMode, on: bool, cx: &mut Context<Self>| {
            icon_button(id, id, help, on).on_click(cx.listener(move |m, _, _, cx| {
                m.prefs.view = v;
                m.scroll.0.borrow().base_handle.set_offset(point(px(0.0), px(0.0)));
                cx.notify();
            }))
        };
        let at = (self.prefs.tile_size - MIN_TILE) / (MAX_TILE - MIN_TILE) * (SLIDER_W - 10.0);
        let track = self.slider.clone();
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
            .when(tile, |d| {
                d.child(div().w(px(1.0)).h(s(14.0)).bg(rgb(t.raised_edge)))
                    .child(div().flex_none().flex().items_center().gap(s(6.0)).child(icon("small", 10.0, t.dim)).child(slider).child(icon("large", 15.0, t.dim)))
            })
    }
}
