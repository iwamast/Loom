//! The tools of a pane in the user's order, and putting them in order.
use super::frame::{Drag, button, icon_button, tip};
use super::places::coll_of;
use super::*;
use crate::settings::{Bars, PARTS};

const SLIDER_W: f32 = 90.0;

fn name_of(id: &str) -> &'static str {
    PARTS.iter().find(|p| p.0 == id).map_or("", |p| p.1)
}

impl Main {
    /// Everything of the upper bar but the path. None: it has no use right now.
    pub(super) fn tool(&self, id: &str, p: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = th();
        let tab = self.tabs.tab();
        let (two, folder) = (tab.panes.len() > 1, &self.tabs.pane(p).p.folder);
        let keys = &self.set.keys;
        let step = |id: &'static str, help: &str, can: bool| icon_button(id, id, keys.hint(help, id), false).when(!can, |b| b.opacity(0.35));
        let split = |vertical: bool, cx: &mut Context<Self>| {
            let (name, help) = if vertical { ("split-v", "上下に分割") } else { ("split-h", "左右に分割") };
            icon_button(name, name, keys.hint(help, name), two && tab.vertical == vertical).on_click(cx.listener(move |m, _, _, cx| m.split(vertical, cx)))
        };
        Some(match id {
            "back" => step("back", "戻る", self.can_travel(p, true)).on_click(cx.listener(|m, _, _, cx| m.travel(true, cx))).into_any_element(),
            "forward" => step("forward", "進む", self.can_travel(p, false)).on_click(cx.listener(|m, _, _, cx| m.travel(false, cx))).into_any_element(),
            "up" => step("up", "上のフォルダへ", self.can_go_up(folder)).on_click(cx.listener(|m, _, _, cx| m.up(cx))).into_any_element(),
            "star" => {
                if folder.is_empty() || coll_of(folder).is_some() {
                    return None;
                }
                let here = self.marks.is_favorite(folder);
                let help = keys.hint(if here { "このフォルダをお気に入りから外す" } else { "このフォルダをお気に入りに追加" }, "star");
                icon_button("star", if here { "star-on" } else { "star" }, help, false).on_click(cx.listener(|m, _, _, cx| m.toggle_folder_favorite(cx))).into_any_element()
            }
            "filter" => {
                let n = self.tabs.pane(p).filter.count();
                icon_button("filters", "filter", keys.hint("フィルタを出す／隠す", "filters"), self.tabs.pane(p).filters_open)
                    .when(n > 0, |b| b.w_auto().px(s(4.0)).gap(s(3.0)).child(
                        div().min_w(s(14.0)).h(s(14.0)).px(s(3.0)).rounded(s(7.0)).bg(rgb(if self.tabs.pane(p).searching() { t.mute } else { t.accent })).text_color(rgb(t.on_accent)).text_size(s(t.size_tiny)).line_height(s(14.0)).text_center().child(n.to_string()),
                    ))
                    .on_click(cx.listener(|m, _, _, cx| m.toggle_filters(cx))).into_any_element()
            }
            "split-h" => split(false, cx).into_any_element(),
            "split-v" => split(true, cx).into_any_element(),
            "apart" if two => icon_button("apart", "apart", keys.hint("別々のタブに分ける", "apart"), false).on_click(cx.listener(|m, _, _, cx| m.apart(m.tabs.tab().id, cx))).into_any_element(),
            "close" if two => icon_button("close-pane", "close", keys.hint("このペインを閉じる", "close-pane"), false).on_click(cx.listener(|m, _, _, cx| m.close_pane(cx))).into_any_element(),
            _ => return None,
        })
    }

    /// The upper bar: with little room some things shrink, and then the path and what leads there get a row of their own.
    pub(super) fn tools(&self, p: usize, width: f32, path: Div, cx: &mut Context<Self>) -> Div {
        let t = th();
        let rows = width < 370.0;
        let ways = |id: &str| ["back", "forward", "up"].contains(&id);
        let row = || div().flex().items_center().gap(s(4.0)).min_w_0();
        let (mut first, mut second, mut path, mut before) = (row(), row().justify_end(), Some(path), "");
        for id in &self.set.bars.top {
            if id == "path" {
                first = first.children(path.take());
                before = "";
                continue;
            }
            // No room for all of them: this one is in the menu of the tab, too.
            if id == "apart" && width < 240.0 {
                continue;
            }
            let Some(e) = self.tool(id, p, cx) else { continue };
            // Splitting is something else than what comes before it.
            let gap = id.starts_with("split") && !before.is_empty() && !before.starts_with("split");
            let gap = gap.then(|| div().flex_none().w(px(1.0)).h(s(16.0)).bg(rgb(t.raised_edge)));
            if rows && !ways(id) { second = second.children(gap).child(e) } else { first = first.children(gap).child(e) }
            before = id;
        }
        let first = first.children(path.take());
        if rows { div().flex().flex_col().gap(s(4.0)).child(first).child(second) } else { first.w_full() }
    }

    /// The right end of the bar below the files.
    pub(super) fn low_tools(&self, p: usize, width: f32, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = th();
        let tile = self.tabs.pane(p).p.view == ViewMode::Tile;
        let mut v: Vec<AnyElement> = vec![];
        for id in &self.set.bars.bottom {
            let part = match id.as_str() {
                "sets" => div().flex_none().child(icon_button("sets", "layers", self.set.keys.hint(words::GATHER, "sets"), self.tabs.pane(p).p.sets).debug_selector(|| "gather".into()).on_click(cx.listener(|m, _, _, cx| m.turn_sets(cx)))),
                "view" => {
                    let b = |id: &'static str, key: &str, help: &str, mode: ViewMode, on: bool, cx: &mut Context<Self>| icon_button(id, id, self.set.keys.hint(help, key), on).on_click(cx.listener(move |m, _, _, cx| m.set_view(mode, cx)));
                    div().flex_none().flex().gap(s(2.0)).child(b("grid", "tiles", "タイル表示", ViewMode::Tile, tile, cx)).child(b("list", "list", "リスト表示", ViewMode::List, !tile, cx))
                }
                "size" if tile && width > 280.0 => {
                    let at = (self.tabs.pane(p).p.tile_size - MIN_TILE) / (MAX_TILE - MIN_TILE) * (SLIDER_W - 10.0);
                    let track = self.tabs.pane(p).slider.clone();
                    let slider = div().id("slider").w(s(SLIDER_W)).h(s(24.0)).flex_none().relative().cursor_pointer()
                        .child(canvas(move |b, _, _| track.set(b), |_, _, _, _| {}).absolute().size_full())
                        .child(div().absolute().top(s(11.0)).w_full().h(s(3.0)).rounded(px(2.0)).bg(rgb(t.raised_edge)))
                        .child(div().absolute().top(s(11.0)).w(s(at + 5.0)).h(s(3.0)).rounded(px(2.0)).bg(rgb(t.accent)))
                        .child(div().absolute().top(s(7.0)).left(s(at)).size(s(10.0)).rounded(s(5.0)).bg(rgb(t.accent)))
                        .on_mouse_down(MouseButton::Left, cx.listener(|m, e: &MouseDownEvent, _, cx| {
                            m.drag = Some(Drag::Slider);
                            m.slide(e.position.x, cx);
                        }));
                    div().flex_none().flex().items_center().gap(s(6.0)).child(icon("small", 10.0, t.dim)).child(slider).child(icon("large", 15.0, t.dim))
                }
                _ => continue,
            };
            if !v.is_empty() {
                v.push(div().flex_none().w(px(1.0)).h(s(14.0)).bg(rgb(t.raised_edge)).into_any_element());
            }
            v.push(part.into_any_element());
        }
        v
    }

    // ---- putting them in order ----

    pub(super) fn save_set(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = self.set.save() {
            self.error = Some(format!("アプリの設定を保存できません: {e:#}"));
        }
        cx.notify();
    }

    fn change_bars(&mut self, f: impl FnOnce(&mut Bars), cx: &mut Context<Self>) {
        f(&mut self.set.bars);
        self.save_set(cx);
    }

    /// The dragged part has come over another one.
    pub(super) fn part_over(&mut self, id: &str, cx: &mut Context<Self>) {
        let (Some(Drag::Part), Some((what, last))) = (self.drag, &mut self.part) else { return };
        if what == id {
            *last = None;
            return;
        }
        // It has just made room: parts of unequal width would jump back and forth.
        if last.as_deref() == Some(id) {
            return;
        }
        let low = |x: &str| PARTS.iter().any(|p| p.0 == x && p.2);
        let row = self.set.bars.row(low(id));
        let (from, Some(to)) = (row.iter().position(|x| x == what), row.iter().position(|x| x == id)) else { return };
        if low(what) == low(id) {
            let what = what.clone();
            *last = Some(id.into());
            self.set.bars.put(&what, if from.is_some_and(|f| f < to) { to + 1 } else { to });
            cx.notify();
        }
    }

    pub(super) fn end_arranging(&mut self, cx: &mut Context<Self>) {
        self.arranging = false;
        // Back to where it was started from.
        if let Some(x) = &mut self.setup {
            x.front = true;
        }
        cx.notify();
    }

    fn part_chip(&self, id: &str, at: Option<(usize, usize)>, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = th();
        let held = self.part.as_ref().is_some_and(|p| p.0 == id);
        let key: SharedString = id.to_string().into();
        let (press, over, back) = (id.to_string(), id.to_string(), id.to_string());
        let small = |sign: &'static str, help: String, can: bool, f: Box<dyn Fn(&mut Bars)>, cx: &mut Context<Self>| {
            setup::way(div().id(SharedString::from(format!("{sign}{id}"))).w(s(24.0)).h(s(24.0)).flex_none().flex().items_center().justify_center().rounded(s(t.r_button)).border_1().border_color(rgba(0)).quiet(t.dim).text_size(s(t.size_tiny)).child(sign))
                .tooltip(tip(help)).when(!can, |d| d.opacity(0.3))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .when(can, |d| d.cursor_pointer().group(LIT).hover(|x| x.bg(rgb(t.hover)).text_color(rgb(t.dim_on))).on_click(cx.listener(move |m, _, _, cx| m.change_bars(|b| f(b), cx))))
        };
        let name = name_of(id);
        let chip = div().id(key).flex_none().h(s(28.0)).flex().items_center().rounded(s(t.r_button)).border_1().border_color(rgb(if held { t.accent } else { t.raised_edge })).bg(rgb(if held { t.selected } else { t.raised })).text_color(rgb(t.item))
            .cursor(CursorStyle::OpenHand)
            .on_mouse_down(MouseButton::Left, cx.listener(move |m, _, _, cx| {
                cx.stop_propagation();
                (m.drag, m.part) = (Some(Drag::Part), Some((press.clone(), None)));
                cx.notify();
            }))
            .on_mouse_move(cx.listener(move |m, _, _, cx| m.part_over(&over, cx)));
        let Some((i, last)) = at else {
            return chip.pl(s(8.0)).child(name).child(small("＋", format!("「{name}」を戻す"), true, Box::new(move |b| b.put(&back, usize::MAX)), cx));
        };
        let (l, r, x) = (id.to_string(), id.to_string(), id.to_string());
        chip.child(small("◀", format!("「{name}」を左へ"), i > 0, Box::new(move |b| b.put(&l, i.saturating_sub(1))), cx))
            .child(div().px(s(2.0)).child(name))
            .child(small("▶", format!("「{name}」を右へ"), i < last, Box::new(move |b| b.put(&r, i + 2)), cx))
            .when(id != "path", |d| d.child(small("✕", format!("「{name}」を外す"), true, Box::new(move |b| b.take(&x)), cx)))
    }

    /// Between the tabs and the panes, which show every change at once.
    pub(super) fn bars_editor(&self, cx: &mut Context<Self>) -> Div {
        let t = th();
        let b = &self.set.bars;
        let line = |name: &'static str, chips: Vec<AnyElement>| {
            div().flex_none().flex().items_start().gap(s(8.0)).child(div().w(s(110.0)).flex_none().pt(s(5.0)).text_color(rgb(t.heading)).child(name))
                .child(div().flex_1().min_w_0().flex().flex_wrap().gap(s(4.0)).children(chips))
        };
        let row = |ids: &[String], cx: &mut Context<Self>| ids.iter().enumerate().map(|(i, id)| self.part_chip(id, Some((i, ids.len() - 1)), cx).into_any_element()).collect::<Vec<_>>();
        let off: Vec<_> = if b.off.is_empty() { vec![div().pt(s(5.0)).quiet(t.dim).child("なし").into_any_element()] } else { b.off.iter().map(|id| self.part_chip(id, None, cx).into_any_element()).collect() };
        div().id("bars-editor").min_h_0().overflow_y_scroll().m(s(4.0)).p(s(10.0)).flex().flex_col().gap(s(8.0)).rounded(s(t.r_pane)).border_1().border_dashed().border_color(rgb(t.accent)).bg(rgb(t.field)).text_size(s(t.size_list))
            .child(div().flex_none().flex().flex_wrap().items_center().gap(s(8.0))
                .child(div().flex_none().font_weight(FontWeight::BOLD).text_color(rgb(t.heading)).child("レイアウトを編集"))
                .child(self.help("bars-help", "レイアウトの編集", &["ドラッグか ◀ ▶ で順番を入れ替え、✕ で外せます。変更は、すぐ下の画面に反映されます。", "外した機能も、ショートカットでは使えます。"], cx))
                .child(div().flex_1())
                .child(setup::way(button("bars-reset", "初期の並びに戻す")).on_click(cx.listener(|m, _, _, cx| m.change_bars(|b| *b = Bars::default(), cx))))
                .child(setup::way(button("bars-done", "完了").bg(rgb(t.selected)).border_color(rgb(t.accent)).text_color(rgb(t.strong))).on_click(cx.listener(|m, _, _, cx| m.end_arranging(cx)))))
            .child(line("ペインのツールバー", row(&b.top, cx)))
            .child(line("下部バー", row(&b.bottom, cx)))
            .child(line("外した項目", off))
            .into_plain()
    }
}

/// `overflow_y_scroll` needs an id, which changes the type of the element.
trait IntoPlain {
    fn into_plain(self) -> Div;
}

impl IntoPlain for Stateful<Div> {
    fn into_plain(self) -> Div {
        div().flex_none().max_h(relative(0.6)).flex().flex_col().child(self)
    }
}
