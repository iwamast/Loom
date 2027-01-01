//! The part of the settings about the ends of the names of textures.
use super::dialog::tick_box;
use super::frame::{button, choice, icon_button};
use super::panel::{joined, segment};
use super::setup::{field, new_input, plain, say, way};
use super::*;
use clio_catalog::{SHARED, EndRow, Holds, doubled, first_table, read_ends};

/// Letters of the channels, as in the pictures.
const LETTERS: [&str; 4] = ["R", "G", "B", "A"];
/// Width of what is in one channel.
const CELL: f32 = 138.0;
const BETWEEN: f32 = 6.0;
/// In place of a channel: what is the other way round in the line.
const INVERT: u8 = 4;

/// A line that is being edited. Its ends are in the box.
pub(super) struct Line {
    pub input: Entity<input::TextInput>,
    pub row: EndRow,
}

impl Main {
    fn end_line(&self, row: EndRow, cx: &mut Context<Self>) -> Line {
        let input = new_input(words::ENDS_OF, cx);
        input.update(cx, |i, cx| i.set_text(&row.ends.join(", "), cx));
        Line { input, row }
    }

    /// The table as it was saved last.
    pub(super) fn fill_ends(&mut self, cx: &mut Context<Self>) {
        self.put_ends(self.ends.rows.clone(), cx);
    }

    fn put_ends(&mut self, rows: Vec<EndRow>, cx: &mut Context<Self>) {
        let v = rows.into_iter().map(|r| self.end_line(r, cx)).collect();
        if let Some(x) = &mut self.setup {
            x.ends = v;
        }
        cx.notify();
    }

    /// What is in the boxes now. Lines without an end say nothing.
    fn typed_ends(&self, cx: &App) -> Vec<EndRow> {
        self.setup.iter().flat_map(|x| &x.ends).map(|l| EndRow { ends: read_ends(l.input.read(cx).text()), ..l.row.clone() }).filter(|r| !r.ends.is_empty()).collect()
    }

    pub(super) fn save_ends(&mut self, cx: &mut Context<Self>) {
        let rows = self.typed_ends(cx);
        if self.open.is_none() || !doubled(&rows).is_empty() || rows == self.ends.rows {
            return;
        }
        match self.store_ends(&rows) {
            Ok(()) => {
                self.fill_ends(cx);
                self.relist();
            }
            Err(e) => self.error = Some(format!("{e:#}")),
        }
        cx.notify();
    }

    pub(super) fn store_ends(&mut self, rows: &[EndRow]) -> anyhow::Result<()> {
        let o = self.open.as_mut().ok_or_else(|| anyhow::anyhow!("no project"))?;
        o.project.shared = clio_catalog::save_ends(&o.project.root, rows)?;
        (self.error, self.note) = (None, Some(format!("{SHARED} に保存しました")));
        self.take_ends();
        Ok(())
    }

    /// The settings are open, and nothing is changed in the table there.
    pub(super) fn ends_as_saved(&self, cx: &App) -> bool {
        self.setup.as_ref().is_some_and(|x| x.ends.len() == self.ends.rows.len()) && self.typed_ends(cx) == self.ends.rows
    }

    fn end_row_of(&mut self, n: usize) -> Option<&mut EndRow> {
        self.setup.as_mut()?.ends.get_mut(n).map(|l| &mut l.row)
    }

    fn hold(&mut self, n: usize, channel: usize, h: Holds, cx: &mut Context<Self>) {
        self.menu = Menu::None;
        if let Some(r) = self.end_row_of(n) {
            r.hold(channel, h);
        }
        cx.notify();
    }

    fn end_cell(&self, n: usize, channel: usize, r: &EndRow, cx: &mut Context<Self>) -> Div {
        let t = th();
        let (now, menu) = (r.channels[channel], Menu::Ends(n as u16, channel as u8));
        let letters = if channel == 0 && r.color().is_some() { "RGB" } else { LETTERS[channel] };
        let list = self.popup(self.menu == menu, false, 160.0, |cx| {
            // Colors take three channels: they begin at the first.
            Holds::ALL.into_iter().filter(|h| channel == 0 || !h.is_color()).enumerate().map(|(i, h)| choice(("holds", i), h.name(), h == now).on_click(cx.listener(move |m, _, _, cx| m.hold(n, channel, h, cx))).into_any_element()).collect()
        }, cx);
        let c = if now == Holds::Nothing { t.mute } else { t.item };
        div().relative().flex_none().child(way(button(("end-cell", n * 8 + channel), "").debug_selector(move || format!("end-{n}-{channel}")).w(s(CELL)).gap(s(6.0)))
            .child(div().flex_none().text_size(s(t.size_small)).quiet(t.faint).child(letters))
            .child(super::frame::text(now.name()).flex_1().min_w_0().text_color(rgb(c)))
            .child(div().flex_none().quiet(t.dim).child("▾")).on_click(cx.listener(move |m, _, _, cx| m.toggle_menu(menu, cx)))).children(list)
    }

    fn invert_cell(&self, n: usize, r: &EndRow, cx: &mut Context<Self>) -> Option<Div> {
        let t = th();
        let used: Vec<usize> = (0..4).filter(|i| r.channels[*i] != Holds::Nothing && !r.channels[*i].is_color()).collect();
        if used.is_empty() {
            return None;
        }
        let menu = Menu::Ends(n as u16, INVERT);
        let on: String = used.iter().filter(|i| r.inverted[**i]).map(|i| LETTERS[*i]).collect();
        let list = self.popup(self.menu == menu, true, 170.0, |cx| {
            used.iter().map(|&i| div().id(("invert", i)).h(s(28.0)).px(s(10.0)).flex().items_center().gap(s(8.0)).cursor_pointer().group(LIT).hover(|x| x.bg(rgb(t.hover)))
                .child(tick_box(r.inverted[i])).child(format!("{}　{}", LETTERS[i], r.channels[i].name()))
                .on_click(cx.listener(move |m, _, _, cx| {
                    if let Some(r) = m.end_row_of(n) {
                        r.inverted[i] = !r.inverted[i];
                    }
                    cx.notify();
                })).into_any_element()).collect()
        }, cx);
        let none = on.is_empty();
        Some(div().relative().flex_none().child(way(button(("end-cell", n * 8 + 5), "").debug_selector(move || format!("end-{n}-invert")).gap(s(6.0)))
            .child(div().flex_none().text_size(s(t.size_small)).quiet(t.faint).child(words::INVERT))
            .child(div().text_color(rgb(if none { t.mute } else { t.item })).child(if none { "—".to_string() } else { on }))
            .child(div().quiet(t.dim).child("▾")).on_click(cx.listener(move |m, _, _, cx| m.toggle_menu(menu, cx)))).children(list))
    }

    pub(super) fn ends_section(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let (t, Some(x)) = (th(), &self.setup) else { return div() };
        let now = self.typed_ends(cx);
        let twice = doubled(&now);
        let (changed, first) = (now != self.ends.rows || x.ends.len() != now.len(), now == first_table());
        let fit = twice.is_empty() && now != self.ends.rows;
        let rows: Vec<_> = x.ends.iter().enumerate().map(|(n, l)| {
            let ends = read_ends(l.input.read(cx).text());
            let bad: Vec<&String> = ends.iter().filter(|e| twice.contains(&e.to_ascii_lowercase())).collect();
            let r = &l.row;
            let color = r.color();
            let mut cells = div().flex().flex_wrap().items_center().gap(s(BETWEEN)).child(self.end_cell(n, 0, r, cx));
            if color == Some(Holds::Normal) {
                let ways = [(words::DIRECTX, false), (words::OPENGL, true)].map(|(word, gl)| {
                    let (d, on) = segment(("way", n * 2 + usize::from(gl)), word, r.opengl == gl, false);
                    (d.debug_selector(move || format!("end-{n}-{word}")).on_click(cx.listener(move |m, _, _, cx| {
                        if let Some(r) = m.end_row_of(n) {
                            r.opengl = gl;
                        }
                        cx.notify();
                    })), on)
                });
                cells = cells.child(joined(ways.into()));
            }
            for c in if color.is_some() { 3..4 } else { 1..4 } {
                cells = cells.child(self.end_cell(n, c, r, cx));
            }
            let cells = cells.children(self.invert_cell(n, r, cx));
            div().flex().flex_col().gap(s(6.0)).pb(s(10.0)).border_b_1().border_color(rgb(t.edge))
                .child(div().flex().items_center().gap(s(6.0)).child(field(&l.input, window, cx).max_w_full().when(!bad.is_empty(), |d| d.border_color(rgb(t.warn))))
                    .child(icon_button(("end-drop", n), "close", words::DROP_ROW, false).on_click(cx.listener(move |m, _, _, cx| {
                        if let Some(x) = m.setup.as_mut().filter(|x| n < x.ends.len()) {
                            x.ends.remove(n);
                        }
                        m.menu = Menu::None;
                        cx.notify();
                    }))))
                .children((!bad.is_empty()).then(|| say(listing::fill(words::DOUBLED, &[&bad.iter().map(|b| b.as_str()).collect::<Vec<_>>().join(", ")])).text_color(rgb(t.warn))))
                .children(ends.is_empty().then(|| say(words::NO_ENDS)))
                .child(cells)
        }).collect();
        let file = format!("「{}」を押したときだけ、プロジェクト直下の {SHARED} に書き込みます。プロジェクトを共有する全員に同じ表が効きます。ほかの内容は残します。", words::SAVE);
        div().flex().flex_col().gap(s(10.0))
            .child(self.head_help(words::ENDS, "ends-help", &[
                "ファイル名の末尾が何の画像かを決める表です。同じフォルダで、末尾の前が同じ名前の画像を、一覧で 1 つのセットにまとめます。",
                "末尾はコンマで区切っていくつでも書けます。大文字と小文字は区別しません。_1k や _4K-PNG のような解像度は、除いて見ます。",
                "BaseColor・Normal・Emissive は R・G・B をまとめて使います。「反転」は、Smoothness を Roughness として使うときのように、中身が逆の画像に付けます。",
                &file,
            ], cx))
            .children(rows)
            .child(div().flex().flex_wrap().gap(s(6.0))
                .child(plain("end-new", words::NEW_ROW).on_click(cx.listener(|m, _, w, cx| {
                    let l = m.end_line(EndRow::default(), cx);
                    w.focus(&l.input.read(cx).focus.clone(), cx);
                    if let Some(x) = &mut m.setup {
                        x.ends.push(l);
                    }
                    cx.notify();
                })))
                .child(plain("ends-first", words::FIRST_TABLE).when(first, |d| d.opacity(0.4)).when(!first, |d| d.on_click(cx.listener(|m, _, _, cx| m.put_ends(first_table(), cx)))))
                .child(div().flex_1())
                .child(plain("ends-revert", words::REVERT).debug_selector(|| "ends-revert".into()).when(!changed, |d| d.opacity(0.4)).when(changed, |d| d.on_click(cx.listener(|m, _, _, cx| m.fill_ends(cx)))))
                .child(plain("ends-save", words::SAVE).debug_selector(|| "ends-save".into()).when(!fit, |d| d.opacity(0.4)).when(fit, |d| d.on_click(cx.listener(|m, _, _, cx| m.save_ends(cx))))))
    }
}
