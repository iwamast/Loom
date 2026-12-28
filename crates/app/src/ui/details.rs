//! Right side: preview and facts about the selection. Folds into a narrow strip.
use super::frame::{band, button, icon_button, tip};
use super::*;

/// Side of the icon of a file that has no preview.
const ICON: f32 = 96.0;

impl Main {
    fn fold_details(&mut self, open: bool, cx: &mut Context<Self>) {
        self.layout.details_open = open;
        cx.notify();
    }

    pub(super) fn details_strip(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = th();
        div()
            .id("details-strip")
            .flex_none()
            .w(s(30.0))
            .h_full()
            .rounded(s(t.r_panel))
            .bg(rgb(t.aside))
            .group(LIT).hover(|x| x.bg(rgb(t.band)))
            .cursor_pointer()
            .flex()
            .flex_col()
            .items_center()
            .gap(s(8.0))
            .pt(s(8.0))
            .text_size(s(t.size_small))
            .text_color(rgb(t.heading))
            .font_weight(FontWeight::BOLD)
            .child(icon("unfold", 14.0, t.dim))
            .child(div().flex().flex_col().items_center().child("詳").child("細"))
            .on_click(cx.listener(|m, _, _, cx| m.fold_details(true, cx)))
    }

    pub(super) fn details(&mut self, width: f32, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = th();
        let panel = head_of_details(width, cx);
        let copy = button("copy", "パスをコピー").tooltip(tip(self.set.keys.hint("選択したもののパスをコピー", "copy-path"))).flex_1().justify_center().h(s(28.0)).on_click(cx.listener(|m, _, _, cx| m.copy_paths(&m.selection(), cx)));
        if self.tabs.cur().selected.len() > 1 {
            let sum = self.tabs.cur().selected.iter().filter_map(|r| self.entry(r)).map(|e| e.size).sum();
            return panel
                .child(
                    div().flex_none().px(s(12.0)).py(s(10.0))
                        .child(div().text_size(s(14.0)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.strong)).child(format!("{} 個を選択中", self.tabs.cur().selected.len())))
                        .child(div().quiet(t.dim).child(format!("合計 {}", listing::file_size(sum)))),
                )
                .child(self.tag_panel(cx))
                .child(div().flex_none().flex().p(s(12.0)).child(copy));
        }
        let sel = self.tabs.cur().selected.first().and_then(|r| self.entry(r)).cloned();
        let (Some(e), Some(o)) = (sel, &self.open) else {
            return panel.child(
                div().flex_1().flex().flex_col().items_center().justify_center().gap(s(12.0)).p(s(24.0)).text_size(s(t.size)).quiet(t.faint)
                    .child(icon("empty", 44.0, t.bar))
                    .child(div().flex().flex_col().items_center().child("アセットを選択すると").child("ここに詳細が表示されます")),
            );
        };
        let path = o.project.display_path(&e.rel, self.prefs.full_paths);
        let abs = o.project.abs(&e.rel);
        let rel = e.rel.clone();
        let open = button("locate", "フォルダを開く").flex_1().justify_center().h(s(28.0)).on_click(cx.listener(move |m, _, w, cx| m.show_in_folder(rel.clone(), w, cx)));
        let open = (self.tabs.cur().flat() && e.kind != Kind::Dir).then_some(open);
        let shown = abs.clone();
        let reveal = button("reveal", "エクスプローラーで表示").flex_1().justify_center().h(s(28.0)).on_click(move |_, _, cx| cx.reveal_path(&shown));
        let height = (width - 2.0) * 0.75;
        let pic = if e.kind == Kind::Other {
            // As Explorer shows it: there is no picture of what is in it.
            let side = f32::from(s(ICON));
            div().size_full().flex().items_center().justify_center().child(div().size(px(side)).child(self.file_icon(&abs, e.key, !e.online, side, window.scale_factor()))).into_any_element()
        } else {
            self.picture(&e, f32::from(s(height)), window.scale_factor())
        };
        let mut rows = facts(&e);
        rows.push(("場所", path));
        let rows = rows.into_iter().map(|(k, v)| {
            let value = div().flex_1().min_w_0().pt(s(1.0)).font(t.mono.clone()).text_size(s(t.size_small)).text_color(rgb(t.item)).child(v);
            div().flex().gap(s(8.0)).child(div().w(s(76.0)).flex_none().quiet(t.faint).child(k)).child(value)
        });
        let tags = self.tag_panel(cx);
        panel
            .child(div().flex_none().mt(s(6.0)).w_full().h(s(height)).bg(rgb(t.preview)).flex().justify_center().child(div().size(s(height)).child(pic)))
            .child(
                div().flex_none().px(s(12.0)).pt(s(10.0)).pb(s(4.0))
                    .child(div().text_size(s(14.0)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.strong)).child(e.name().to_string()))
                    // The first line below says it already.
                    .when(e.kind != Kind::Other, |d| d.child(div().quiet(t.dim).child(kind_name(&e)))),
            )
            .child(band("情報").mx(s(6.0)).mt(s(4.0)).px(s(12.0)))
            .child(div().flex_none().flex().flex_col().gap(s(5.0)).px(s(12.0)).py(s(8.0)).children(rows))
            .child(tags)
            .child(div().flex_none().flex().flex_wrap().gap(s(6.0)).p(s(12.0)).children(open).child(copy).child(reveal))
    }
}

/// The panel with nothing but its title.
pub(super) fn head_of_details(width: f32, cx: &mut Context<Main>) -> Stateful<Div> {
    let t = th();
    let head = band("詳細").mx(s(6.0)).mt(s(6.0)).pl(s(12.0)).pr(s(4.0)).h(s(30.0))
        .child(icon_button("fold", "fold", "右にたたむ", false).on_click(cx.listener(|m, _, _, cx| m.fold_details(false, cx))));
    let panel = div().id("details-panel").w(s(width)).flex_none().h_full().overflow_y_scroll().bg(rgb(t.aside)).border_1().border_color(rgb(t.pane_edge));
    panel.rounded(s(t.r_panel)).flex().flex_col().text_size(s(t.size_list)).child(head)
}

pub(super) fn kind_name(e: &Entry) -> String {
    match e.kind {
        Kind::Dir => "フォルダ".into(),
        Kind::Image => "テクスチャ".into(),
        Kind::Mesh => "メッシュ".into(),
        Kind::Other => e.ext().to_uppercase(),
    }
}

fn facts(e: &Entry) -> Vec<(&'static str, String)> {
    let mut v = vec![];
    if e.kind == Kind::Dir {
        return v;
    }
    v.push(("形式", e.ext().to_uppercase()));
    v.push(("サイズ", listing::file_size(e.size)));
    let m = &e.meta;
    if let (Some(w), Some(h)) = (m.width, m.height) {
        v.push(("解像度", format!("{w} × {h}")));
    }
    if let (Some(b), Some(c)) = (m.bits, m.channels) {
        v.push(("ビット深度", format!("{b} bit{} × {c} ch", if m.float { " float" } else { "" })));
    }
    if let Some(t) = m.triangles {
        v.push(("三角形", listing::thousands(t)));
    }
    if let Some(n) = m.vertices {
        v.push(("頂点", listing::thousands(n)));
    }
    if let Some(p) = m.parts {
        v.push(("メッシュ数", p.to_string()));
    }
    v.push(("更新日時", local_time(e.mtime)));
    if e.online {
        v.push(("状態", "オンラインのみの可能性（自動ではダウンロードしません）".into()));
    }
    if let Some(err) = &m.error {
        v.push(("エラー", err.clone()));
    }
    v
}
