//! Editing the context menu and the external tools in it. Every change is saved at once.
use super::dialog::{Dialog, done_button, tick_box};
use super::frame::{button, icon_button, text, tip};
use super::*;
use crate::menu::{self, For, LINE, Tool};

const FIELDS: [(&str, &str); 7] = [
    ("表示名", "例: Photoshop で開く"),
    ("プログラム", r"C:\Program Files\…\app.exe"),
    ("引数", "{files}"),
    ("作業フォルダ", "空なら、開いているフォルダ"),
    ("拡張子", "png, tga（空ならすべて）"),
    ("選択数の下限", "0"),
    ("選択数の上限", "0（制限なし）"),
];

const HELP: &str = "引数に使えるもの: {files} 選択したものを 1 つずつ　{file} 最初の 1 つ　{files:|} すべてを | でつなぐ　{list} 一覧ファイル（UTF-8、{list16} は UTF-16）　{folder} 開いているフォルダ。空白を含む引数は \"…\" で囲みます。";

/// A tool being added or changed.
pub(super) struct ToolForm {
    pub id: String,
    fields: Vec<Entity<input::TextInput>>,
    on: For,
    pipe: bool,
    error: Option<String>,
}

impl Main {
    fn menu_changed(&mut self, f: impl FnOnce(&mut menu::Menu), cx: &mut Context<Self>) {
        f(&mut self.menu_set);
        if let Err(e) = self.menu_set.save() {
            self.error = Some(format!("メニューの設定を保存できません: {e:#}"));
        }
        cx.notify();
    }

    pub(super) fn menu_editor(&self, blank: bool, cx: &mut Context<Self>) -> Div {
        let t = th();
        let list = if blank { &self.menu_set.blank } else { &self.menu_set.items };
        let tab = |id: &'static str, label: &'static str, on: bool, cx: &mut Context<Self>| {
            button(id, label).when(on, |b| b.bg(rgb(t.selected)).border_color(rgb(t.accent)).text_color(rgb(t.strong))).on_click(cx.listener(move |m, _, _, cx| {
                if let Some(Dialog::Menu { blank }) = m.dialogs.front_mut() {
                    *blank = id == "for-blank";
                }
                cx.notify();
            }))
        };
        let last = list.len().saturating_sub(1);
        let step = |i: usize, id: &'static str, sign: &'static str, help: &'static str, by: isize, can: bool, cx: &mut Context<Self>| {
            div().id((id, i)).size(s(22.0)).flex_none().flex().items_center().justify_center().rounded(s(t.r_button)).text_color(rgb(t.dim)).child(sign).when(!can, |d| d.opacity(0.25))
                .when(can, |d| d.cursor_pointer().hover(|x| x.bg(rgb(t.hover))).tooltip(tip(help)).on_click(cx.listener(move |m, _, _, cx| m.menu_changed(|s| s.list(blank).swap(i, i.saturating_add_signed(by)), cx))))
        };
        let edit = |id: (&'static str, usize), tool: Tool, cx: &mut Context<Self>| button(id, "設定").h(s(20.0)).on_click(cx.listener(move |m, _, w, cx| m.open_tool(tool.clone(), w, cx)));
        let name = |e: &str| {
            let lost = self.menu_set.tool(e).is_some_and(|t| !t.path().is_file());
            let d = div().flex_1().min_w_0().flex().items_center().gap(s(6.0));
            if e == LINE { d.child(div().h(px(1.0)).w_full().bg(rgb(t.dim))) } else { d.child(text(self.menu_set.label(e).0).min_w_0()).when(lost, |d| d.child(div().flex_none().text_color(rgb(t.warn)).child("⚠ プログラムなし"))) }
        };
        let row = || div().flex().items_center().gap(s(4.0)).h(s(26.0)).px(s(8.0)).rounded(s(t.r_button)).hover(|x| x.bg(rgb(t.band)));
        let rows: Vec<_> = list.iter().enumerate().map(|(i, e)| {
            row().child(name(e))
                .children(self.menu_set.tool(e).map(|x| edit(("edit", i), x.clone(), cx)))
                .child(step(i, "up", "↑", "上へ", -1, i > 0, cx))
                .child(step(i, "down", "↓", "下へ", 1, i < last, cx))
                .child(div().id(("out", i)).size(s(22.0)).flex_none().flex().items_center().justify_center().rounded(s(t.r_button)).cursor_pointer().hover(|x| x.bg(rgb(t.hover))).tooltip(tip("メニューから外す")).child(icon("close", 9.0, t.dim))
                    .on_click(cx.listener(move |m, _, _, cx| m.menu_changed(|s| drop(s.list(blank).remove(i)), cx))))
        }).collect();
        let add: Vec<_> = [LINE.to_string()].into_iter().chain(self.menu_set.missing(blank)).enumerate().map(|(i, e)| {
            let label = if e == LINE { "区切り線".to_string() } else { self.menu_set.label(&e).0 };
            let tool = self.menu_set.tool(&e).cloned();
            row().child(div().id(("add", i)).flex_1().min_w_0().h_full().flex().items_center().gap(s(6.0)).cursor_pointer().child(icon("plus", 11.0, t.dim)).child(text(label).min_w_0())
                .on_click(cx.listener(move |m, _, _, cx| m.menu_changed(|s| s.list(blank).push(e.clone()), cx))))
                .children(tool.map(|x| edit(("edit2", i), x, cx)))
        }).collect();
        let column = |id: &'static str, title: &'static str, rows: Vec<Div>| {
            div().flex_1().min_w_0().flex().flex_col().gap(s(4.0)).child(div().flex_none().text_color(rgb(t.heading)).text_size(s(t.size_small)).child(title))
                .child(div().id(id).h(s(380.0)).overflow_y_scroll().p(s(4.0)).rounded(s(t.r_button)).bg(rgb(t.field)).children(rows))
        };
        div().flex().flex_col()
            .child(div().flex().gap(s(6.0)).child(tab("for-items", "ファイル・フォルダの上", !blank, cx)).child(tab("for-blank", "空いているところ", blank, cx)))
            .child(div().flex().gap(s(12.0)).child(column("now", "いまのメニュー（上から順）", rows)).child(column("more", "追加できるもの（クリックで末尾に追加）", add)))
            .child(div().text_color(rgb(t.dim)).text_size(s(t.size_small)).child("使えない場面の項目は自動で隠れます。変更はすぐに保存され、すべてのプロジェクトで共通です。"))
            .child(
                div().flex().gap(s(6.0))
                    .child(button("new-tool", "外部ツールを追加…").h(s(28.0)).on_click(cx.listener(|m, _, w, cx| m.open_tool(Tool { args: "{files}".into(), min: 1, ..Default::default() }, w, cx))))
                    .child(button("reset", "並びを初期状態に戻す").h(s(28.0)).tooltip(tip("登録した外部ツールは消えません")).on_click(cx.listener(move |m, _, _, cx| m.menu_changed(|s| s.reset(blank), cx))))
                    .child(div().flex_1())
                    .child(done_button("done", "閉じる").on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx)))),
            )
    }

    fn open_tool(&mut self, t: Tool, window: &mut Window, cx: &mut Context<Self>) {
        let n = |n: usize| if n == 0 { String::new() } else { n.to_string() };
        let values = [t.name.clone(), t.exe.clone(), t.args.clone(), t.folder.clone(), t.exts.clone(), n(t.min), n(t.max)];
        let fields: Vec<_> = FIELDS.iter().zip(values).map(|((_, hint), v)| {
            let i = cx.new(input::TextInput::new);
            i.update(cx, |i, cx| {
                i.placeholder = (*hint).into();
                i.set_text(&v, cx);
            });
            i
        }).collect();
        let first = fields[0].read(cx).focus.clone();
        self.show_dialog(Dialog::Tool(ToolForm { id: t.id, fields, on: t.on, pipe: t.pipe, error: None }), window, cx);
        window.focus(&first, cx);
    }

    fn form(&mut self) -> Option<&mut ToolForm> {
        if let Some(Dialog::Tool(f)) = self.dialogs.front_mut() { Some(f) } else { None }
    }

    /// Keys in the form; false when they are not for it.
    pub(super) fn form_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(f) = self.form() else { return false };
        let at = f.fields.iter().position(|i| i.read(cx).focus.is_focused(window));
        if at.is_some_and(|i| f.fields[i].read(cx).composing()) {
            return true;
        }
        match e.keystroke.key.as_str() {
            "tab" => {
                let n = f.fields.len();
                let to = at.map_or(0, |i| if e.keystroke.modifiers.shift { i + n - 1 } else { i + 1 } % n);
                f.fields[to].update(cx, |i, cx| {
                    i.select_all(cx);
                    window.focus(&i.focus, cx);
                });
                true
            }
            "enter" => {
                self.save_tool(window, cx);
                true
            }
            _ => false,
        }
    }

    fn save_tool(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = self.form() else { return };
        let v: Vec<String> = f.fields.iter().map(|i| i.read(cx).text().trim().to_string()).collect();
        let number = |s: &str| if s.is_empty() { Some(0) } else { s.parse::<usize>().ok() };
        let error = if v[0].is_empty() {
            Some("表示名を入れてください")
        } else if v[1].is_empty() {
            Some("プログラムを選んでください")
        } else if number(&v[5]).is_none() || number(&v[6]).is_none() {
            Some("選択数は数字で入れてください")
        } else {
            None
        };
        if let Some(e) = error {
            f.error = Some(e.into());
            return cx.notify();
        }
        let t = Tool {
            id: f.id.clone(), on: f.on, pipe: f.pipe,
            name: v[0].clone(), exe: v[1].clone(), args: v[2].clone(), folder: v[3].clone(), exts: v[4].clone(), min: number(&v[5]).unwrap(), max: number(&v[6]).unwrap(),
        };
        self.menu_changed(|s| s.put_tool(t), cx);
        self.close_dialog(window, cx);
    }

    fn choose_program(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = self.form() else { return };
        let field = f.fields[1].clone();
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("プログラム（.exe）を選ぶ".into()) });
        cx.spawn_in(window, async move |_, cx| {
            if let Ok(Ok(Some(p))) = rx.await {
                if let Some(p) = p.first() {
                    let _ = field.update(cx, |i, cx| i.set_text(&p.to_string_lossy(), cx));
                }
            }
        })
        .detach();
    }

    pub(super) fn tool_form(&self, f: &ToolForm, cx: &mut Context<Self>) -> Div {
        let t = th();
        let line = |label: &'static str| div().flex().items_center().gap(s(10.0)).child(div().w(s(100.0)).flex_none().text_color(rgb(t.dim)).child(label));
        let boxed = |i: usize| div().flex_1().min_w_0().h(s(26.0)).px(s(6.0)).rounded(s(t.r_button)).bg(rgb(t.field)).border_1().border_color(rgb(t.raised_edge)).child(f.fields[i].clone());
        let rows = (0..5).map(|i| {
            line(FIELDS[i].0).child(boxed(i)).when(i == 1, |d| d.child(icon_button("browse", "folder", "プログラムを選ぶ", false).on_click(cx.listener(|m, _, w, cx| m.choose_program(w, cx)))))
        });
        let rows: Vec<_> = rows.collect();
        let on = |id: &'static str, label: &'static str, v: For, cx: &mut Context<Self>| {
            button(id, label).when(f.on == v, |b| b.bg(rgb(t.selected)).border_color(rgb(t.accent))).on_click(cx.listener(move |m, _, _, cx| {
                if let Some(f) = m.form() {
                    f.on = v;
                }
                cx.notify();
            }))
        };
        let id = f.id.clone();
        div().flex().flex_col()
            .children(rows)
            .child(div().text_color(rgb(t.dim)).text_size(s(t.size_small)).child(HELP))
            .child(line("対象").child(on("on-both", "ファイルとフォルダ", For::Both, cx)).child(on("on-files", "ファイルだけ", For::Files, cx)).child(on("on-folders", "フォルダだけ", For::Folders, cx)))
            .child(line("選択数").child(boxed(5).flex_none().w(s(70.0))).child("以上").child(boxed(6).flex_none().w(s(110.0))).child("以下"))
            .child(
                div().id("pipe").flex().items_center().gap(s(6.0)).cursor_pointer().child(tick_box(f.pipe)).child("選択したものを標準入力で渡す（PowerRename 用: UTF-16、? 区切り）").on_click(cx.listener(|m, _, _, cx| {
                    if let Some(f) = m.form() {
                        f.pipe = !f.pipe;
                    }
                    cx.notify();
                })),
            )
            .children(f.error.clone().map(|e| div().text_color(rgb(t.warn)).child(e)))
            .child(
                div().flex().gap(s(6.0))
                    .when(!id.is_empty(), |d| d.child(button("drop-tool", "このツールの登録を消す").h(s(28.0)).on_click(cx.listener(move |m, _, w, cx| {
                        let id = id.clone();
                        m.menu_changed(|s| s.remove_tool(&id), cx);
                        m.close_dialog(w, cx);
                    }))))
                    .child(div().flex_1())
                    .child(button("cancel-tool", "キャンセル").h(s(28.0)).on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx))))
                    .child(done_button("save-tool", "保存").on_click(cx.listener(|m, _, w, cx| m.save_tool(w, cx)))),
            )
    }
}
