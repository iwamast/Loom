//! Windows inside the window: questions, lists of failures, and the progress of running operations.
use super::files::SHOW_AFTER;
use super::frame::{band, button, text};
use super::*;
use clio_files::{Answer, Choice, Clash, Failure};
use std::path::Path;
use std::sync::atomic::Ordering;

pub(super) enum Dialog {
    /// Something of that name is there already.
    Clash { job: usize, clash: Clash, answer: std::sync::mpsc::Sender<Answer>, all: bool },
    Failed { title: String, list: Vec<Failure> },
    /// Closing the window while something runs.
    Quit,
    /// Editing the menu for the empty area, or the one for files and folders.
    Menu { blank: bool },
    Tool(editor::ToolForm),
    /// A favourite, or something on the shelf, whose file or folder is gone.
    Lost { link: Link, path: String },
    /// Deleting a tab of the shelf with something on it.
    DropShelf { id: u64 },
}

/// Where something points at a file.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Link {
    Favorite,
    /// In this tab.
    Shelf(u64),
}

/// The way out of every dialog that has only one.
fn main_button(id: &'static str, label: impl Into<SharedString>) -> Stateful<Div> {
    let t = th();
    button(id, label).h(s(28.0)).px(s(14.0)).bg(rgb(t.selected)).border_color(rgb(t.accent)).text_color(rgb(t.strong))
}

/// Size and time, or what a folder holds at its top.
fn describe(p: &Path) -> String {
    let Ok(m) = std::fs::metadata(p) else { return "—".into() };
    let time = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(String::new(), |d| local_time((d.as_nanos() / 100) as i64));
    if m.is_dir() {
        let n = std::fs::read_dir(p).map_or(0, |d| d.count());
        return format!("フォルダ（{n} 個の項目）　{time}");
    }
    format!("{}　{time}", listing::file_size(m.len()))
}

impl Main {
    pub(super) fn show_dialog(&mut self, d: Dialog, window: &mut Window, cx: &mut Context<Self>) {
        self.close_quick(cx); // the viewer's window would cover it
        self.finish_rename(false, cx);
        (self.menu, self.context, self.carry, self.press) = (Menu::None, None, None, None);
        // What the user is in the middle of stays in front, except that a form belongs on top of its list.
        if matches!(d, Dialog::Tool(_)) { self.dialogs.push_front(d) } else { self.dialogs.push_back(d) }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // An unanswered question counts as "cancel".
        self.dialogs.pop_front();
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn answer(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Dialog::Clash { answer, all, .. }) = self.dialogs.pop_front() {
            let _ = answer.send(Answer { choice, all });
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn dialog_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if self.form_key(e, window, cx) {
            return;
        }
        match (e.keystroke.key.as_str(), self.dialogs.front()) {
            ("enter", Some(Dialog::Lost { link, path })) => self.relocate(*link, path.clone(), window, cx),
            ("enter", Some(Dialog::DropShelf { id })) => self.drop_shelf_now(*id, window, cx),
            ("escape", _) | ("enter", Some(Dialog::Failed { .. })) => self.close_dialog(window, cx),
            _ => {}
        }
    }

    fn relocate(&mut self, link: Link, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.close_dialog(window, cx);
        self.find_lost(link, path, window, cx);
    }

    fn drop_shelf_now(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.close_dialog(window, cx);
        self.drop_shelf(id, true, window, cx);
    }

    fn drop_shelf_body(&self, id: u64, cx: &mut Context<Self>) -> Div {
        let (name, n) = self.shelves.tab(id).map_or((String::new(), 0), |t| (t.name.clone(), t.items.len()));
        div().flex().flex_col().child(format!("「{name}」には {n} 件が置かれています。タブごとシェルフから外しますか？")).child("ファイルやフォルダそのものは消えません。Ctrl+Z で元に戻せます。").child(
            div().flex().justify_end().gap(s(6.0))
                .child(button("keep-shelf", "キャンセル").h(s(28.0)).px(s(12.0)).on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx))))
                .child(main_button("drop-shelf", "タブを削除").on_click(cx.listener(move |m, _, w, cx| m.drop_shelf_now(id, w, cx)))),
        )
    }

    /// Called when the user wants to close the window; tells whether it may.
    pub(super) fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.busy() {
            if !self.dialogs.iter().any(|d| matches!(d, Dialog::Quit)) {
                self.show_dialog(Dialog::Quit, window, cx);
                // Before any other question.
                self.dialogs.rotate_right(1);
            }
            return false;
        }
        true
    }

    fn quit_after_cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.files.quitting = true;
        for id in self.files.jobs.iter().map(|j| j.id).collect::<Vec<_>>() {
            self.cancel_job(id, cx);
        }
        self.close_dialog(window, cx);
        if !self.busy() {
            window.remove_window();
        }
    }

    pub(super) fn dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let t = th();
        let (title, width, body): (_, f32, _) = match self.dialogs.front()? {
            Dialog::Clash { clash, all, .. } => ("同じ名前のものがあります", 520.0, self.clash_body(clash, *all, cx)),
            Dialog::Failed { title, list } => ("できなかったものがあります", 620.0, self.failed_body(title, list, cx)),
            Dialog::Lost { link, path } => (if *link == Link::Favorite { "お気に入りの場所が見つかりません" } else { "シェルフの項目が見つかりません" }, 440.0, self.lost_body(*link, path, cx)),
            Dialog::DropShelf { id } => ("シェルフのタブを削除", 440.0, self.drop_shelf_body(*id, cx)),
            Dialog::Quit => ("処理中です", 460.0, self.quit_body(cx)),
            Dialog::Menu { blank } => ("メニューを編集", 760.0, self.menu_editor(*blank, cx)),
            Dialog::Tool(f) => (if f.id.is_empty() { "外部ツールを追加" } else { "外部ツールを編集" }, 640.0, self.tool_form(f, cx)),
        };
        let v = window.viewport_size();
        let room = (f32::from(v.width) / t.scale - 40.0, f32::from(v.height) / t.scale - 80.0);
        let frame = div()
            .w(s(width.min(room.0)))
            .max_h(s(room.1))
            .flex()
            .flex_col()
            .bg(rgb(t.pane))
            .border_1()
            .border_color(rgb(t.raised_edge))
            .rounded(s(t.r_panel))
            .shadow_lg()
            .overflow_hidden()
            .text_size(s(t.size_list))
            .child(band(title).rounded_none().h(s(32.0)).px(s(14.0)).text_size(s(t.size)))
            .child(body.p(s(14.0)).gap(s(12.0)));
        Some(div().absolute().inset_0().occlude().bg(rgba(0x000000a0)).flex().items_center().justify_center().child(frame))
    }

    fn clash_body(&self, c: &Clash, all: bool, cx: &mut Context<Self>) -> Div {
        let t = th();
        let root = self.open.as_ref().map(|o| o.project.root.clone()).unwrap_or_default();
        let place = |p: &Path| match p.parent() {
            Some(d) if d.to_string_lossy().contains(clio_files::archive::TEMP) => "展開したもの".to_string(),
            Some(d) => files::relative(&root, d).map_or_else(|| if d == root { "/".into() } else { d.display().to_string() }, |r| format!("/{r}")),
            None => String::new(),
        };
        let side = |label: &'static str, p: &Path| {
            div().flex().gap(s(10.0)).child(div().w(s(76.0)).flex_none().text_color(rgb(t.faint)).child(label)).child(
                div().flex_1().min_w_0().child(text(place(p)).text_color(rgb(t.item))).child(div().text_color(rgb(t.dim)).text_size(s(t.size_small)).child(describe(p))),
            )
        };
        let both = c.from_dir && c.to_dir;
        let b = |id: &'static str, label: &'static str, choice: Choice, cx: &mut Context<Self>| button(id, label).h(s(28.0)).px(s(12.0)).on_click(cx.listener(move |m, _, w, cx| m.answer(choice, w, cx)));
        let buttons = div().flex().flex_wrap().justify_end().gap(s(6.0))
            .when(both, |d| d.child(b("merge", "中身をまとめる", Choice::Merge, cx)))
            .child(b("replace", "置き換える", Choice::Replace, cx))
            .child(b("both", "両方残す", Choice::KeepBoth, cx))
            .child(b("skip", "スキップ", Choice::Skip, cx))
            .child(b("stop", "中止", Choice::Cancel, cx));
        let tick = div().id("all").flex().items_center().gap(s(6.0)).cursor_pointer().child(tick_box(all))
            .child(if both { "以降の同じ名前のフォルダすべてに適用" } else { "以降の同じ名前のファイルすべてに適用" })
            .on_click(cx.listener(|m, _, _, cx| {
                if let Some(Dialog::Clash { all, .. }) = m.dialogs.front_mut() {
                    *all = !*all;
                }
                cx.notify();
            }));
        div().flex().flex_col()
            .child(div().text_size(s(14.0)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.strong)).child(c.to.file_name().unwrap_or_default().to_string_lossy().into_owned()))
            .child(side("今あるもの", &c.to))
            .child(side("入れるもの", &c.from))
            .child(div().text_color(rgb(t.dim)).text_size(s(t.size_small)).child("「置き換える」を選ぶと、今あるほうはごみ箱に入ります（元に戻せます）。"))
            .child(tick)
            .child(buttons)
    }

    fn failed_body(&self, title: &str, list: &[Failure], cx: &mut Context<Self>) -> Div {
        const SHOWN: usize = 300;
        let t = th();
        let root = self.open.as_ref().map(|o| o.project.root.clone()).unwrap_or_default();
        let rows = list.iter().take(SHOWN).map(|f| {
            div().py(s(4.0)).border_b_1().border_color(rgb(t.pane_edge))
                .child(div().text_color(rgb(t.item)).child(files::relative(&root, &f.path).map_or_else(|| f.path.display().to_string(), |r| format!("/{r}"))))
                .child(div().text_color(rgb(t.warn)).text_size(s(t.size_small)).child(f.why.clone()))
        });
        let more = (list.len() > SHOWN).then(|| div().pt(s(6.0)).text_color(rgb(t.dim)).child(format!("ほか {} 件", list.len() - SHOWN)));
        div().flex().flex_col().min_h_0()
            .child(div().flex_none().child(format!("{title}: {} 件はできませんでした。これらのファイルは元のままです。", list.len())))
            .child(div().id("failures").flex_1().min_h_0().overflow_y_scroll().px(s(8.0)).rounded(s(t.r_button)).bg(rgb(t.field)).children(rows).children(more))
            .child(div().flex_none().flex().justify_end().child(main_button("ok", "閉じる").on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx)))))
    }

    fn lost_body(&self, link: Link, path: &str, cx: &mut Context<Self>) -> Div {
        let t = th();
        let label = match link {
            Link::Favorite => self.marks.favorites().iter().find(|f| f.path == path).map(|f| f.label()),
            Link::Shelf(t) => self.shelves.tab(t).and_then(|t| t.items.iter().find(|i| i.place.path == path)).map(|i| i.label()),
        };
        let label = label.unwrap_or(path).to_string();
        let full = self.open.as_ref().map_or(String::new(), |o| o.project.display_path(path, self.prefs.full_paths));
        let (gone, find) = (path.to_string(), path.to_string());
        div().flex().flex_col()
            .child(div().flex().gap(s(8.0)).text_size(s(14.0)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.strong)).child(div().flex_none().text_color(rgb(t.warn)).child("⚠")).child(div().min_w_0().child(format!("「{label}」が見つかりません"))))
            .child("移動か削除された可能性があります。登録は残っています。")
            .child(div().px(s(10.0)).py(s(6.0)).rounded(s(4.0)).bg(rgb(t.field)).text_color(rgb(t.dim)).font(t.mono.clone()).text_size(s(t.size_small)).child(full))
            .child(div().flex().flex_wrap().justify_end().gap(s(6.0))
                .child(button("lost-remove", if link == Link::Favorite { "お気に入りから外す" } else { "シェルフから外す" }).h(s(28.0)).px(s(12.0)).on_click(cx.listener(move |m, _, w, cx| {
                    m.close_dialog(w, cx);
                    match link {
                        Link::Favorite => m.unfavorite(&gone, cx),
                        Link::Shelf(t) => m.unshelve(t, &gone, cx),
                    }
                })))
                .child(button("lost-close", "閉じる").h(s(28.0)).px(s(12.0)).on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx))))
                .child(main_button("lost-find", "場所を指定し直す…").on_click(cx.listener(move |m, _, w, cx| m.relocate(link, find.clone(), w, cx)))))
    }

    fn quit_body(&self, cx: &mut Context<Self>) -> Div {
        div().flex().flex_col().child("ファイルの処理が終わっていません。中止して閉じると、済んだ分はそのまま残ります。").child(
            div().flex().justify_end().gap(s(6.0))
                .child(button("quit", "中止して閉じる").h(s(28.0)).px(s(12.0)).on_click(cx.listener(|m, _, w, cx| m.quit_after_cancel(w, cx))))
                .child(main_button("stay", "続ける").on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx)))),
        )
    }

    /// Bottom right, one line for each operation that takes a while.
    pub(super) fn progress(&self, cx: &mut Context<Self>) -> Option<Div> {
        let t = th();
        let rows: Vec<_> = self.files.jobs.iter().filter(|j| j.since.elapsed() > SHOW_AFTER).map(|j| {
            let (done, total) = (j.shared.done.load(Ordering::Relaxed), j.shared.total.load(Ordering::Relaxed));
            let part = if total == 0 { 0.0 } else { (done as f32 / total as f32).min(1.0) };
            let (id, stopping) = (j.id, j.shared.cancel.load(Ordering::Relaxed));
            let state = if stopping { "中止しています…".into() } else if total == 0 { "準備中…".into() } else { format!("{:.0}%", part * 100.0) };
            div().flex().flex_col().gap(s(5.0)).p(s(10.0))
                .child(div().flex().items_center().gap(s(8.0)).child(text(j.title.clone()).flex_1().min_w_0().text_color(rgb(t.strong))).child(div().flex_none().text_color(rgb(t.dim)).child(state))
                    .when(!stopping, |d| d.child(button(("cancel", id), "キャンセル").on_click(cx.listener(move |m, _, _, cx| m.cancel_job(id, cx))))))
                .child(div().h(s(4.0)).w_full().rounded(px(2.0)).bg(rgb(t.raised_edge)).child(div().h_full().w(relative(part)).rounded(px(2.0)).bg(rgb(t.accent))))
                .child(text(j.shared.name.lock().unwrap().clone()).text_size(s(t.size_small)).text_color(rgb(t.faint)))
        }).collect();
        (!rows.is_empty()).then(|| {
            div().absolute().right(s(14.0)).bottom(s(32.0)).w(s(360.0)).occlude().bg(rgb(t.raised)).border_1().border_color(rgb(t.raised_edge)).rounded(s(t.r_band)).shadow_lg().text_size(s(t.size_list)).children(rows)
        })
    }
}

pub(super) fn tick_box(on: bool) -> Div {
    let t = th();
    div().size(s(14.0)).flex_none().flex().items_center().justify_center().rounded(px(2.0)).border_1().border_color(rgb(if on { t.accent } else { t.raised_edge }))
        .bg(rgb(if on { t.accent } else { t.field })).text_size(s(t.size_tiny)).text_color(rgb(t.on_accent)).child(if on { "✓" } else { "" })
}

pub(super) fn done_button(id: &'static str, label: &'static str) -> Stateful<Div> {
    main_button(id, label)
}
