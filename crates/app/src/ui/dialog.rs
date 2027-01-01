//! Windows inside the window: questions, lists of failures, and the progress of running operations.
use super::files::SHOW_AFTER;
use super::frame::{band, button, text};
use super::places::Trouble;
use super::*;
use clio_files::{Answer, Choice, Clash, Failure};
use std::path::Path;
use std::sync::atomic::Ordering;

pub(super) enum Dialog {
    /// Something of that name is there already.
    Clash { job: usize, clash: Clash, answer: std::sync::mpsc::Sender<Answer>, all: bool },
    Failed { title: String, list: Vec<Failure> },
    /// Whether the project in this folder is the one that was elsewhere, or that it should be.
    Heir { root: PathBuf, heir: clio_catalog::Heir, asked: bool },
    /// Which one the open project takes over.
    Heirs { root: PathBuf, list: Vec<clio_catalog::Heir> },
    /// A project of the list that is not there.
    Stray { root: PathBuf },
    /// Closing the window: to wait or to end? `keep`: always so from now on.
    Close { keep: bool },
    /// Closing the window while something runs.
    Quit,
    /// One tag would become another that is there already; how many files have the two.
    Merge { from: String, to: String, files: (usize, usize) },
    Tool(editor::ToolForm),
    /// A favourite, or something on the shelf, whose file or folder is gone.
    Lost { link: Link, path: String },
    /// Many files that would each start a program.
    Many { rels: Vec<String> },
    /// Deleting a tab of the shelf with something on it.
    DropShelf { id: u64 },
    /// No name yet for what stands for the root in copied paths.
    Variable { input: Entity<input::TextInput>, rels: Vec<String>, error: Option<String> },
    /// The user's data goes to another place; `used`: some is there already.
    Home { to: PathBuf, used: bool, error: Option<String> },
    Rule(super::rules::RuleForm),
    /// A name for saved tabs.
    Name { input: Entity<input::TextInput>, what: super::spaces::Naming },
    /// Files that are about to go, with all of a texture among them.
    Delete { rels: Vec<String>, sets: usize },
    Moved { text: String, new: PathBuf, old: PathBuf, aside: Option<String> },
}

/// Where something points at a file.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Link {
    Favorite,
    /// In this tab.
    Shelf(u64),
}

/// The way out of every dialog that has only one.
pub(super) fn main_button(id: &'static str, label: impl Into<SharedString>) -> Stateful<Div> {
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
        // Nobody would see it.
        self.come_back(false, cx);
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
        // Other keys may be text for a box in the dialog.
        if ["enter", "escape", "tab"].contains(&e.keystroke.key.as_str()) {
            cx.stop_propagation();
        }
        if self.form_key(e, window, cx) {
            return;
        }
        match (e.keystroke.key.as_str(), self.dialogs.front()) {
            ("enter", Some(Dialog::Lost { link, path })) => self.relocate(*link, path.clone(), window, cx),
            ("enter", Some(Dialog::Many { .. })) if !e.is_held => self.open_many(window, cx),
            ("enter", Some(Dialog::Delete { .. })) if !e.is_held => self.delete_now(window, cx),
            ("enter", Some(Dialog::Merge { from, to, .. })) => self.merge_now(from.clone(), to.clone(), window, cx),
            ("enter", Some(Dialog::Heir { asked: false, .. })) if !e.is_held => self.answer_heir(true, window, cx),
            ("enter", Some(Dialog::Close { .. })) if !e.is_held => self.answer_close(false, window, cx),
            ("enter", Some(Dialog::DropShelf { id })) => self.drop_shelf_now(*id, window, cx),
            ("enter" | "escape", Some(Dialog::Variable { input, .. } | Dialog::Name { input, .. } | Dialog::Rule(super::rules::RuleForm { name: input, .. }))) if input.read(cx).composing() => {}
            ("enter", Some(Dialog::Variable { .. })) => self.save_variable(window, cx),
            ("enter", Some(Dialog::Name { .. })) => self.named(window, cx),
            ("enter", Some(Dialog::Rule(_))) => self.save_rule_form(window, cx),
            // It cannot be stopped halfway.
            ("escape", Some(Dialog::Home { .. })) if self.moving => {}
            ("escape", _) | ("enter", Some(Dialog::Failed { .. } | Dialog::Moved { .. })) => self.close_dialog(window, cx),
            _ => {}
        }
    }

    fn relocate(&mut self, link: Link, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.close_dialog(window, cx);
        self.find_lost(link, path, window, cx);
    }

    /// Registers the folder that a link leads to, and shows it.
    pub(super) fn register_lost(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.close_dialog(window, cx);
        if let Some(o) = &self.open {
            self.add_outside(&[o.project.abs(&path)], cx);
            if self.external.root_of(&path).is_some() {
                self.open_place(path, cx);
            }
        }
    }

    fn drop_shelf_now(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.close_dialog(window, cx);
        self.drop_shelf(id, cx);
    }

    fn drop_shelf_body(&self, id: u64, cx: &mut Context<Self>) -> Div {
        let (name, n) = self.shelves.tab(id).map_or((String::new(), 0), |t| (t.name.clone(), t.items.iter().filter(|i| !i.is_bar()).count()));
        div().flex().flex_col().child(format!("シェルフ「{name}」（{n} 件）を削除しますか？ 開いているすべての分割から消えます。")).child("置いてあるファイルやフォルダそのものは消えません。Ctrl+Z で元に戻せます。").child(
            div().flex().justify_end().gap(s(6.0))
                .child(button("keep-shelf", "キャンセル").h(s(28.0)).px(s(12.0)).on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx))))
                .child(main_button("drop-shelf", "シェルフを削除").on_click(cx.listener(move |m, _, w, cx| m.drop_shelf_now(id, w, cx)))),
        )
    }

    /// Called when the user wants to close the window; tells whether it may.
    pub(super) fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.moving {
            self.note = Some("個人データを写しています。終わってから閉じてください".into());
            cx.notify();
            return false;
        }
        if self.busy() || self.packing.get() {
            if !self.dialogs.iter().any(|d| matches!(d, Dialog::Quit)) {
                self.show_dialog(Dialog::Quit, window, cx);
                // Before any other question.
                self.dialogs.rotate_right(1);
            }
            return false;
        }
        true
    }

    pub(super) fn quit_after_cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.files.quitting = true;
        for id in self.files.jobs.iter().map(|j| j.id).collect::<Vec<_>>() {
            self.cancel_job(id, cx);
        }
        self.stop_pack(cx);
        self.close_dialog(window, cx);
        if !self.busy() && !self.packing.get() {
            window.remove_window();
        }
    }

    /// After the last of what had to be stopped first.
    pub(super) fn quit_if_done(&mut self, window: &mut Window) {
        if self.files.quitting && !self.busy() && !self.packing.get() {
            self.save_prefs();
            window.remove_window();
        }
    }

    pub(super) fn dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let t = th();
        let (title, width, body): (_, f32, _) = match self.dialogs.front()? {
            Dialog::Clash { clash, all, .. } => ("同じ名前のものがあります", 520.0, self.clash_body(clash, *all, cx)),
            Dialog::Failed { title, list } => ("できなかったものがあります", 620.0, self.failed_body(title, list, cx)),
            Dialog::Lost { link, path } if self.trouble(path) == Some(Trouble::Loose) => ("外部フォルダの登録が外れています", 480.0, self.lost_body(*link, path, cx)),
            Dialog::Lost { link, path } if self.trouble(path) == Some(Trouble::Away) => ("今は開けません", 480.0, self.lost_body(*link, path, cx)),
            Dialog::Lost { link, path } => (if *link == Link::Favorite { "お気に入りの場所が見つかりません" } else { "シェルフの項目が見つかりません" }, 440.0, self.lost_body(*link, path, cx)),
            Dialog::Many { rels } => ("まとめて開く", 440.0, self.many_body(rels, cx)),
            Dialog::DropShelf { id } => ("シェルフを削除", 440.0, self.drop_shelf_body(*id, cx)),
            Dialog::Variable { input, error, .. } => ("変数つきパスの変数名", 560.0, self.variable_body(input, error.as_deref(), window, cx)),
            Dialog::Home { to, used, error } => ("個人データの保存先を変える", 600.0, self.home_body(to, *used, error.as_deref(), cx)),
            Dialog::Moved { text, new, old, aside } => ("個人データの保存先", 600.0, self.moved_body(text, new, old, aside.as_deref(), cx)),
            Dialog::Rule(f) => (f.title(), 620.0, self.rule_body(f, window, cx)),
            Dialog::Name { input, what } => (what.title(), 420.0, self.name_body(input, window, cx)),
            Dialog::Delete { rels, sets } => (words::DELETE_SET, 520.0, self.delete_body(rels, *sets, cx)),
            Dialog::Heir { root, heir, asked } => (if *asked { words::MOVED_ASK_TITLE } else { words::MOVED_TAKE_TITLE }, 560.0, self.heir_body(root, heir, *asked, cx)),
            Dialog::Heirs { root, list } => (words::MOVED_TAKE_TITLE, 600.0, self.heirs_body(root, list, cx)),
            Dialog::Stray { root } => (words::MOVED_STRAY_TITLE, 520.0, self.stray_body(root, cx)),
            Dialog::Close { keep } => (words::WAIT_TITLE, 480.0, self.close_body(*keep, cx)),
            Dialog::Quit => ("処理中です", 460.0, self.quit_body(cx)),
            Dialog::Merge { from, to, files } => ("タグの統合", 460.0, self.merge_body(from, to, *files, cx)),
            Dialog::Tool(f) => (if f.id.is_empty() { "外部ツールを追加" } else { "外部ツールを編集" }, 640.0, self.tool_form(f, cx)),
        };
        let help: Option<(&'static str, &[&str])> = match self.dialogs.front()? {
            Dialog::Variable { .. } => Some(("variable-help", &["変数名は、Maya や Houdini でプロジェクトのルートを表す環境変数の名前です。", "半角の英数字と _ が使えます（先頭は数字以外）。", "保存先の cliotheca.project.json は、プロジェクトを共有する全員が使うファイルです。書き換えるのは、プロジェクト名と変数名の行だけです。"])),
            Dialog::Tool(_) => Some(("tool-help", &super::editor::HELP)),
            _ => None,
        };
        let help = help.map(|(id, lines)| self.help_in(id, title, lines, 320.0, true, cx));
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
            .child(band(title).rounded_none().h(s(32.0)).pl(s(14.0)).pr(s(6.0)).text_size(s(t.size)).children(help))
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
            div().flex().gap(s(10.0)).child(div().w(s(76.0)).flex_none().quiet(t.faint).child(label)).child(
                div().flex_1().min_w_0().child(text(place(p)).text_color(rgb(t.item))).child(div().quiet(t.dim).text_size(s(t.size_small)).child(describe(p))),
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
            .child(div().quiet(t.dim).text_size(s(t.size_small)).child("「置き換える」を選ぶと、今あるほうはごみ箱に入ります（元に戻せます）。"))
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
        let more = (list.len() > SHOWN).then(|| div().pt(s(6.0)).quiet(t.dim).child(format!("ほか {} 件", list.len() - SHOWN)));
        div().flex().flex_col().min_h_0()
            .child(div().flex_none().child(format!("{title}: {} 件はできませんでした。これらのファイルは元のままです。", list.len())))
            .child(div().id("failures").flex_1().min_h_0().overflow_y_scroll().px(s(8.0)).rounded(s(t.r_button)).bg(rgb(t.field)).children(rows).children(more))
            .child(div().flex_none().flex().justify_end().child(main_button("ok", "閉じる").on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx)))))
    }

    fn lost_body(&self, link: Link, path: &str, cx: &mut Context<Self>) -> Div {
        let t = th();
        let label = match link {
            Link::Favorite => self.marks.favorites().iter().find(|f| f.path == path).map(|f| f.label().to_string()),
            Link::Shelf(t) => self.shelves.tab(t).and_then(|t| t.items.iter().find(|i| i.place.path == path)).map(|i| self.shelf_label(i)),
        };
        let label = label.unwrap_or(path.to_string());
        let full = self.open.as_ref().map_or(String::new(), |o| o.project.display_path(path, self.prefs.full_paths));
        let (gone, find) = (path.to_string(), path.to_string());
        let (head, why) = match self.trouble(path) {
            Some(Trouble::Loose) => (format!("「{label}」は、登録した外部フォルダの中にありません"), "フォルダはそのまま残っています。外部フォルダに登録すると、また中を開けます。"),
            Some(Trouble::Away) => (format!("「{label}」を、今は確かめられません"), "ドライブやネットワークにつながっていないようです。登録は残っていて、つながると、そのまま使えるようになります。"),
            _ => (format!("「{label}」が見つかりません"), "移動か削除された可能性があります。登録は残っています。"),
        };
        let loose = self.trouble(path) == Some(Trouble::Loose);
        div().flex().flex_col()
            .child(div().flex().gap(s(8.0)).text_size(s(14.0)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.strong)).child(div().flex_none().text_color(rgb(t.warn)).child("⚠")).child(div().min_w_0().child(head)))
            .child(why)
            .child(div().px(s(10.0)).py(s(6.0)).rounded(s(4.0)).bg(rgb(t.field)).quiet(t.dim).font(t.mono.clone()).text_size(s(t.size_small)).child(full))
            .child(div().flex().flex_wrap().justify_end().gap(s(6.0))
                .child(button("lost-remove", if link == Link::Favorite { "お気に入りから外す" } else { "シェルフから外す" }).h(s(28.0)).px(s(12.0)).on_click(cx.listener(move |m, _, w, cx| {
                    m.close_dialog(w, cx);
                    match link {
                        Link::Favorite => m.unfavorite(&gone, cx),
                        Link::Shelf(t) => m.unshelve(t, &gone, cx),
                    }
                })))
                .child(button("lost-close", "閉じる").h(s(28.0)).px(s(12.0)).on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx))))
                .child(if loose {
                    main_button("lost-add", "登録して開く").on_click(cx.listener(move |m, _, w, cx| m.register_lost(find.clone(), w, cx)))
                } else {
                    main_button("lost-find", "場所を指定し直す…").on_click(cx.listener(move |m, _, w, cx| m.relocate(link, find.clone(), w, cx)))
                }))
    }

    fn merge_now(&mut self, from: String, to: String, window: &mut Window, cx: &mut Context<Self>) {
        self.close_dialog(window, cx);
        self.retag(&from, &to, false, cx);
    }

    fn merge_body(&self, from: &str, to: &str, files: (usize, usize), cx: &mut Context<Self>) -> Div {
        let n = |n: usize| listing::thousands(n as u64);
        let names = (from.to_string(), to.to_string());
        div().flex().flex_col().child(format!("タグ「{from}」（{} 件）を、すでにある「{to}」（{} 件）にまとめます。", n(files.0), n(files.1)))
            .child(format!("「{from}」は一覧からなくなります。Ctrl+Z で元に戻せます。"))
            .child(
                div().flex().justify_end().gap(s(6.0))
                    .child(button("keep-tags", "キャンセル").h(s(28.0)).px(s(12.0)).on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx))))
                    .child(main_button("merge-tags", format!("{} 件をまとめる", n(files.0))).on_click(cx.listener(move |m, _, w, cx| m.merge_now(names.0.clone(), names.1.clone(), w, cx)))),
            )
    }

    /// Asks first if a texture is among them: it looks like one thing, and is many files.
    pub(super) fn ask_delete(&mut self, rels: &[String], window: &mut Window, cx: &mut Context<Self>) {
        let v = self.tabs.cur();
        let sets = v.selected.iter().filter(|r| v.sets.all.contains_key(*r)).count();
        if sets == 0 {
            return self.delete(rels, cx);
        }
        self.show_dialog(Dialog::Delete { rels: rels.to_vec(), sets }, window, cx);
    }

    fn delete_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Delete { rels, .. }) = self.dialogs.front() else { return };
        let rels = rels.clone();
        self.close_dialog(window, cx);
        self.delete(&rels, cx);
    }

    fn delete_body(&self, rels: &[String], sets: usize, cx: &mut Context<Self>) -> Div {
        let (t, n) = (th(), rels.len());
        let lone = sets == 1 && self.tabs.cur().selected.len() == 1;
        let pictures = rels.iter().all(|r| self.entry(r).is_some_and(|e| e.kind == Kind::Image));
        let ask = if lone { listing::fill(words::DELETE_ASK_ONE, &[&n]) } else { listing::fill(words::DELETE_ASK, &[&sets, &n]) };
        let flat = self.tabs.cur().flat();
        let rows = rels.iter().take(300).map(|r| div().py(s(2.0)).text_color(rgb(t.item)).child(if flat { r.clone() } else { r.rsplit('/').next().unwrap_or(r).to_string() }));
        let more = (n > 300).then(|| div().py(s(2.0)).quiet(t.dim).child(format!("ほか {} 件", n - 300)));
        div().flex().flex_col().min_h_0()
            .child(div().flex_none().child(ask).child(words::DELETE_NOTE))
            .child(div().id("doomed").flex_1().min_h_0().overflow_y_scroll().px(s(10.0)).py(s(4.0)).rounded(s(t.r_button)).bg(rgb(t.field)).children(rows).children(more))
            .child(div().flex_none().flex().justify_end().gap(s(6.0))
                .child(button("keep-files", words::CANCEL).h(s(28.0)).px(s(12.0)).on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx))))
                .child(main_button("delete-files", listing::fill(if pictures { words::DELETE_PICTURES } else { words::DELETE_FILES }, &[&n])).on_click(cx.listener(|m, _, w, cx| m.delete_now(w, cx)))))
    }

    fn quit_body(&self, cx: &mut Context<Self>) -> Div {
        div().flex().flex_col().child("ファイルの処理が終わっていません。中止して閉じると、済んだ分はそのまま残ります。").child(
            div().flex().justify_end().gap(s(6.0))
                .child(button("quit", "中止して閉じる").h(s(28.0)).px(s(12.0)).on_click(cx.listener(|m, _, w, cx| m.quit_after_cancel(w, cx))))
                .child(main_button("stay", "続ける").on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx)))),
        )
    }

    /// Bottom right, one line for each operation that takes a while.
    pub(super) fn progress(&self, window: &Window, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let t = th();
        let rows: Vec<_> = self.files.jobs.iter().filter(|j| j.since.elapsed() > SHOW_AFTER).map(|j| {
            let (done, total) = (j.shared.done.load(Ordering::Relaxed), j.shared.total.load(Ordering::Relaxed));
            let part = if total == 0 { 0.0 } else { (done as f32 / total as f32).min(1.0) };
            let (id, stopping) = (j.id, j.shared.cancel.load(Ordering::Relaxed));
            let state = if stopping { "中止しています…".into() } else if total == 0 { "準備中…".into() } else { format!("{:.0}%", part * 100.0) };
            div().flex().flex_col().gap(s(5.0)).p(s(10.0))
                .child(div().flex().items_center().gap(s(8.0)).child(text(j.title.clone()).flex_1().min_w_0().text_color(rgb(t.strong))).child(div().flex_none().quiet(t.dim).child(state))
                    .when(!stopping, |d| d.child(button(("cancel", id), "キャンセル").on_click(cx.listener(move |m, _, _, cx| m.cancel_job(id, cx))))))
                .child(div().h(s(4.0)).w_full().rounded(px(2.0)).bg(rgb(t.raised_edge)).child(div().h_full().w(relative(part)).rounded(px(2.0)).bg(rgb(t.accent))))
                .child(text(j.shared.name.lock().unwrap().clone()).text_size(s(t.size_small)).quiet(t.faint))
        }).collect();
        (!rows.is_empty()).then(|| {
            // Above the status bar and the bar at the bottom of a pane; with one pane over the other, not up to the bar of the upper one.
            let free = if self.setup_front() || self.open.is_none() { 400.0 } else { self.pane_size(self.tabs.tab().panes.len() - 1, window).1 - 40.0 };
            div().id("progress").absolute().right(s(14.0)).bottom(s(64.0)).max_h(s(free.max(80.0))).overflow_y_scroll().w(s(360.0)).occlude().bg(rgb(t.raised)).border_1().border_color(rgb(t.raised_edge)).rounded(s(t.r_band)).shadow_lg().text_size(s(t.size_list)).children(rows)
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
