//! Pages of the settings about data: the project's shared file, where the user's own data lies, and the index.
use super::dialog::{Dialog, done_button};
use super::frame::{band, button, icon_button, text};
use super::places::coll_of;
use super::setup::{field, plain, say, strong};
use super::*;
use loom_catalog::{SHARED, copy_home, drop_cache_of, target, use_home, valid_variable};
use std::path::Path;

/// The line that names the root in another program.
fn env_line(variable: &str, root: &Path) -> String {
    format!("{variable} = {}", root.to_string_lossy().replace('\\', "/"))
}

fn mono(x: impl Into<SharedString>) -> Div {
    let t = th();
    div().flex_1().min_w(s(160.0)).px(s(10.0)).py(s(6.0)).rounded(s(4.0)).bg(rgb(t.field)).font(t.mono.clone()).text_size(s(t.size_small)).text_color(rgb(t.item)).child(x.into())
}

/// Said until it is done.
pub(super) const READING: &str = "再読み込みしています…";
pub(super) const MAKING: &str = "サムネイルを再生成しています…";

/// What a new text file with exclusions is called, and what it says.
const LIST: &str = "loomignore.txt";
const LIST_TEXT: &str = "\u{feff}# Loom の一覧から除外するものを、1 行に 1 つ書きます（.gitignore と同じ書き方）。\r\n# 保存すると、数秒で反映されます。# で始まる行は説明です。\r\n#\r\n# 例（使うときは、先頭の # と空白を消します）\r\n# *.tmp\r\n# Saved/\r\n# /Env/Old/\r\n# *_backup*\r\n# !keep_backup.png\r\n\r\n";

impl Main {
    // ---- paths with a variable ----

    /// `$NAME/path/from/the/root`, one line for each. Asks for the name if there is none.
    pub(super) fn copy_var(&mut self, rels: &[String], window: &mut Window, cx: &mut Context<Self>) {
        let Some(o) = &self.open else { return };
        let here = [self.tabs.cur().p.folder.clone()];
        let rels = if rels.is_empty() { &here } else { rels };
        if rels.iter().any(|r| outside(r) || coll_of(r).is_some()) {
            self.note = Some(if rels.iter().any(|r| outside(r)) { "変数つきのパスは、プロジェクトの外のファイルには使えません" } else { "パスをコピーするファイルを選んでください" }.into());
            return cx.notify();
        }
        let Some(v) = o.project.shared.variable.as_ref().filter(|v| valid_variable(v)) else {
            let input = cx.new(input::TextInput::new);
            input.update(cx, |i, _| i.placeholder = "例: TEST_PROJ".into());
            let focus = input.read(cx).focus.clone();
            self.show_dialog(Dialog::Variable { input, rels: rels.to_vec(), error: None }, window, cx);
            return window.focus(&focus, cx);
        };
        let lines: Vec<_> = rels.iter().map(|r| if r.is_empty() { format!("${v}") } else { format!("${v}/{r}") }).collect();
        self.note = Some(if lines.len() == 1 { format!("コピーしました: {}", lines[0]) } else { format!("{} 件の変数つきパスをコピーしました", lines.len()) });
        cx.write_to_clipboard(ClipboardItem::new_string(lines.join("\n")));
        cx.notify();
    }

    fn write_shared(&mut self, name: Option<String>, variable: Option<String>, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let Some(o) = &mut self.open else { return Ok(()) };
        o.project.shared = loom_catalog::save_shared(&o.project.root, name.as_deref(), variable.as_deref())?;
        o.project.name = name.unwrap_or_else(|| o.project.root.file_name().map_or_else(|| o.project.root.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned()));
        self.name_icon();
        self.fill_setup(cx);
        cx.notify();
        Ok(())
    }

    /// The name from the question, then what was asked for in the first place.
    pub(super) fn save_variable(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Variable { input, rels, .. }) = self.dialogs.front() else { return };
        let (v, rels) = (input.read(cx).text().trim().trim_start_matches('$').to_string(), rels.clone());
        let name = self.open.as_ref().and_then(|o| o.project.shared.name.clone());
        let r = if v.is_empty() { Err(anyhow::anyhow!("変数名を入れてください")) } else { self.write_shared(name, Some(v), cx) };
        match r {
            Ok(()) => {
                self.close_dialog(window, cx);
                self.copy_var(&rels, window, cx);
            }
            Err(e) => {
                if let Some(Dialog::Variable { error, .. }) = self.dialogs.front_mut() {
                    *error = Some(format!("{e:#}"));
                }
                cx.notify();
            }
        }
    }

    /// Says what will happen in the project before it does.
    fn shared_note(&self) -> Div {
        let Some(o) = &self.open else { return div() };
        let now = loom_catalog::shared_file(&o.project.root);
        say(if now.exists() && !now.ends_with(SHARED) { format!("保存すると、プロジェクト直下の {} を書き換え、名前を {SHARED} に変えます", now.file_name().unwrap_or_default().to_string_lossy()) } else if now.exists() { format!("保存すると、プロジェクト直下の {SHARED} を書き換えます") } else { format!("保存すると、プロジェクト直下に {SHARED} ができます") })
    }

    pub(super) fn variable_body(&self, input: &Entity<input::TextInput>, error: Option<&str>, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let v = input.read(cx).text().trim().trim_start_matches('$').to_string();
        let v = if valid_variable(&v) { v } else { "変数名".into() };
        div().flex().flex_col()
            .child(div().flex().items_center().gap(s(8.0)).child(div().flex_none().child("変数名")).child(field(input, window, cx)))
            .child(mono(format!("${v}/Textures/texture.png")).flex_none())
            .child(self.shared_note())
            .children(error.map(|e| div().text_color(rgb(t.warn)).child(e.to_string())))
            .child(div().flex().justify_end().gap(s(6.0))
                .child(button("var-cancel", "キャンセル").h(s(28.0)).px(s(12.0)).on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx))))
                .child(done_button("var-save", "保存してコピー").on_click(cx.listener(|m, _, w, cx| m.save_variable(w, cx)))))
    }

    // ---- project ----

    /// The name and the variable from the page.
    pub(super) fn save_shared(&mut self, cx: &mut Context<Self>) {
        let (Some(o), Some(x)) = (&self.open, &self.setup) else { return };
        let of = |i: &Entity<input::TextInput>| Some(i.read(cx).text().trim().to_string()).filter(|v| !v.is_empty());
        let (name, variable) = (of(&x.name), of(&x.variable).map(|v| v.trim_start_matches('$').to_string()));
        if (&name, &variable) == (&o.project.shared.name, &o.project.shared.variable) {
            self.note = Some("変更はありません".into());
            return cx.notify();
        }
        match self.write_shared(name, variable, cx) {
            Ok(()) => (self.error, self.note) = (None, Some(format!("{SHARED} に保存しました"))),
            Err(e) => self.error = Some(format!("{e:#}")),
        }
        cx.notify();
    }

    pub(super) fn page_project(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let (Some(o), Some(x)) = (&self.open, &self.setup) else { return div().child(say("プロジェクトを開くと設定できます").mt(s(32.0))) };
        let root = o.project.root.to_string_lossy().into_owned();
        let row = |name: &'static str| div().flex().flex_wrap().items_center().gap(s(10.0)).child(div().w(s(110.0)).flex_none().child(name));
        let typed = x.variable.read(cx).text().trim().trim_start_matches('$').to_string();
        let example = valid_variable(&typed).then(|| env_line(&typed, &o.project.root));
        let wrong = !typed.is_empty() && example.is_none();
        let copy = root.clone();
        div()
            .child(self.head_help("名前と変数", "project-help", &[
                "プロジェクト名を空にすると、フォルダの名前を使います。",
                "変数名は、Maya や Houdini でルートを表す環境変数の名前です。半角の英数字と _ が使えます（先頭は数字以外）。",
                "loom.project.json は、プロジェクトを共有する全員が使うファイルです。保存を押したときだけ、プロジェクト名と変数名の行を書き換え、ほかの内容は残します。バージョン管理を使っている場合は、ほかのファイルと同じように登録してください。",
            ], cx))
            .child(row("ルート").child(mono(root)).child(plain("copy-root", "コピー").on_click(cx.listener(move |m, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                m.note = Some("ルートのパスをコピーしました".into());
                cx.notify();
            }))))
            .child(row("プロジェクト名").child(field(&x.name, window, cx)))
            .child(row("変数名").child(field(&x.variable, window, cx)))
            .children(wrong.then(|| say("使えない文字があります。半角の英数字と _ だけで、先頭は数字以外にしてください").pl(s(120.0)).text_color(rgb(t.warn))))
            .child(div().flex().child(strong("shared-save", "保存").on_click(cx.listener(|m, _, _, cx| m.save_shared(cx)))))
            .child(self.head_help("Maya.env と houdini.env に書く行", "env-help", &["「変数つきパスをコピー」でコピーしたパスは、それぞれの PC で変数が設定されていると使えます。", "下の行を Maya.env と houdini.env に書いてください。Loom は、どちらのファイルも変更しません。"], cx))
            .child(match example {
                Some(e) => {
                    let line = e.clone();
                    div().flex().flex_wrap().items_center().gap(s(8.0)).child(mono(e)).child(plain("copy-env", "コピー").on_click(cx.listener(move |m, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(line.clone()));
                        m.note = Some("コピーしました".into());
                        cx.notify();
                    })))
                }
                None => say("変数名を入れると、ここに例が出ます"),
            })
            .child(self.light_section(cx))
            // The longest one, which would hide what comes after it.
            .child(self.ends_section(window, cx))
            .text_color(rgb(t.item))
    }

    // ---- where the user's own data lies ----

    fn pick_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("個人データの保存先を選ぶ".into()) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(p))) = rx.await {
                if let Some(p) = p.into_iter().next() {
                    let _ = this.update_in(cx, |m, w, cx| m.offer_home(&p, w, cx));
                }
            }
        })
        .detach();
    }

    /// Says what will happen; nothing is touched yet.
    pub(super) fn offer_home(&mut self, picked: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            self.note = Some("ファイルの処理が終わってから変えてください".into());
            return cx.notify();
        }
        match loom_catalog::places().and_then(|(base, now)| target(&base, &now, picked)) {
            // Lost data can only be found again, not copied.
            Ok((_, false)) if self.homeless.is_some() => self.error = Some("そこには Loom の個人データがありません".into()),
            Ok((to, used)) => self.show_dialog(Dialog::Home { to, used, error: None }, window, cx),
            Err(e) => self.error = Some(format!("{e:#}")),
        }
        cx.notify();
    }

    /// `copy`: takes the data along. Otherwise what is there already is used from now on.
    pub(super) fn move_home(&mut self, copy: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Home { to, error, .. }) = self.dialogs.front_mut() else { return };
        *error = None;
        let to = to.clone();
        if self.moving {
            return;
        }
        self.save_prefs();
        self.moving = true;
        let job = cx.background_executor().spawn(async move {
            let (base, now) = loom_catalog::places()?;
            let aside = if copy { copy_home(&now, &to)? } else { None };
            use_home(&base, &to)?;
            anyhow::Ok((now, to, aside))
        });
        cx.spawn_in(window, async move |this, cx| {
            let r = job.await;
            let _ = this.update_in(cx, |m, w, cx| {
                m.moving = false;
                match r {
                    Ok((old, new, aside)) => {
                        m.close_dialog(w, cx);
                        m.reload_settings(w, cx);
                        let what = if copy { "個人データを写して、保存先を切り替えました" } else { "保存先を切り替えました" };
                        let aside = aside.map_or(String::new(), |a| format!("　そこにあったデータ: {}", a.display()));
                        m.show_dialog(Dialog::Moved { text: what.into(), new, old, aside: (!aside.is_empty()).then_some(aside) }, w, cx);
                    }
                    Err(e) => {
                        if let Some(Dialog::Home { error, .. }) = m.dialogs.front_mut() {
                            *error = Some(format!("切り替えませんでした。いまのデータはそのままです: {e:#}"));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn home_body(&self, to: &Path, used: bool, error: Option<&str>, cx: &mut Context<Self>) -> Div {
        let t = th();
        let now = loom_catalog::places().map_or(String::new(), |p| p.1.to_string_lossy().into_owned());
        let line = |a: &'static str, b: String| div().flex().flex_wrap().items_center().gap(s(8.0)).child(div().w(s(70.0)).flex_none().quiet(t.dim).child(a)).child(mono(b));
        let lost = self.homeless.is_some();
        let what = match (lost, used) {
            (true, _) => "ここにある個人データを使います。",
            (_, true) => "移す先に、もう個人データがあります。どちらを使うか選んでください。",
            _ => "設定、お気に入り、タグ、シェルフなどを新しい場所へ写し、中身が同じか確かめてから切り替えます。元のデータは消さずに残します。",
        };
        let go = |id: &'static str, label: &'static str, copy: bool, cx: &mut Context<Self>| button(id, label).h(s(28.0)).px(s(12.0)).on_click(cx.listener(move |m, _, w, cx| m.move_home(copy, w, cx)));
        div().flex().flex_col()
            .child(what)
            .when(!lost, |d| d.child(line("いま", now)))
            .child(line("新しい場所", to.to_string_lossy().into_owned()))
            .when(used && !lost, |d| d.child(say("「いまのデータを写す」を選ぶと、そこにあるデータは「….old-数字」という名前に変えて残します。「そこにあるデータを使う」を選ぶと、いまのデータは写しません。どちらも消えるものはありません。")))
            .when(!lost, |d| d.child(say("ほかに Loom のウィンドウを開いている場合は、先に閉じてください。")))
            .children(error.map(|e| div().text_color(rgb(t.warn)).child(e.to_string())))
            .child(if self.moving {
                div().flex().justify_end().text_color(rgb(t.strong)).child("写して確かめています…")
            } else {
                div().flex().flex_wrap().justify_end().gap(s(6.0))
                    .child(button("home-stop", "やめる").h(s(28.0)).px(s(12.0)).on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx))))
                    .when(used || lost, |d| d.child(go("home-use", "そこにあるデータを使う", false, cx)))
                    .when(!lost, |d| d.child(done_button("home-copy", if used { "いまのデータを写す" } else { "写して切り替える" }).on_click(cx.listener(|m, _, w, cx| m.move_home(true, w, cx)))))
            })
    }

    pub(super) fn moved_body(&self, what: &str, new: &Path, old: &Path, aside: Option<&str>, cx: &mut Context<Self>) -> Div {
        div().flex().flex_col().child(what.to_string())
            .child(say("いまの保存先")).child(mono(new.to_string_lossy().into_owned()).flex_none())
            .child(say("前の保存先（データは残っています。要らなければ、エクスプローラーで削除できます）")).child(mono(old.to_string_lossy().into_owned()).flex_none())
            .children(aside.map(|a| say(a.to_string())))
            .child(div().flex().justify_end().child(done_button("moved-ok", "閉じる").on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx)))))
    }

    /// The parts in the order in which they stand. Each is on its own, so that it can go to another page.
    pub(super) fn page_general(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        // From what concerns whole projects to details; what is rarely needed comes last.
        let open = self.open.is_some();
        let parts = [Some(self.part_projects(window, cx)), open.then(|| self.part_exclude(window, cx)), Some(self.part_closing(cx)), Some(self.part_exts(window, cx)), Some(self.part_memory(cx)), open.then(|| self.part_again(cx)), Some(self.part_caches(cx)), Some(self.part_home(cx))];
        div().children(parts.into_iter().flatten().map(|p| p.flex().flex_col().gap(s(8.0)))).text_color(rgb(th().item))
    }

    /// Every pane, count and collection follows at once; no file is looked at again.
    pub(super) fn change_exts<R>(&mut self, f: impl FnOnce(&mut filter::Exts) -> R, cx: &mut Context<Self>) -> R {
        let r = f(&mut self.set.kinds);
        filter::use_exts(&self.set.kinds);
        self.save_set(cx);
        self.relist();
        (0..self.tabs.tab().panes.len()).for_each(|i| self.count_kinds(i));
        self.count_soon(cx);
        cx.notify();
        r
    }

    /// What was typed, one or several, for the filter it was asked for.
    pub(super) fn add_ext(&mut self, cx: &mut Context<Self>) {
        let Some((kind, input)) = self.setup.as_ref().and_then(|x| Some((x.ext_for?, x.ext.clone()))) else { return };
        let text = input.read(cx).text().to_string();
        let words: Vec<_> = text.split([',', ';', '、', ' ', '　']).filter(|w| !w.trim().is_empty()).collect();
        let new: Vec<_> = words.iter().filter_map(|w| filter::clean_ext(w)).collect();
        if new.len() < words.len() || new.is_empty() {
            self.note = Some("拡張子を「glb」や「bgeo.sc」のように入れてください".into());
            return cx.notify();
        }
        let moved = self.change_exts(|own| new.iter().filter_map(|x| filter::give_ext(own, kind, x).filter(|o| *o != kind).map(|o| format!("{x} は「{}」から移しました", filter::KINDS[o]))).collect::<Vec<_>>(), cx);
        input.update(cx, |i, cx| i.set_text("", cx));
        self.note = Some(format!("「{}」に {} を追加しました{}", filter::KINDS[kind], new.join("、"), if moved.is_empty() { String::new() } else { format!("（{}）", moved.join("、")) }));
    }

    fn part_exts(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let Some(x) = &self.setup else { return div() };
        let rows = filter::exts_of(&self.set.kinds).into_iter().enumerate().map(|(k, exts)| {
            let color = [t.mesh, t.texture, t.hda, t.sbsar][k];
            let chips: Vec<_> = exts.into_iter().map(|e| {
                let (name, id) = (e.clone(), SharedString::from(format!("ext-{e}")));
                div().h(s(26.0)).flex_none().pl(s(9.0)).pr(s(1.0)).flex().items_center().gap(s(5.0)).rounded(s(13.0)).bg(rgb(t.raised)).border_1().border_color(rgb(t.raised_edge)).child(e)
                    .child(setup::way(icon_button(id, "close", "このフィルタから外す", false).size(s(22.0)).rounded(s(11.0)).border_1().border_color(rgba(0))).on_click(cx.listener(move |m, _, _, cx| m.change_exts(|own| filter::take_ext(own, k, &name), cx))))
            }).collect();
            let add = if x.ext_for == Some(k) {
                div().flex().items_center().gap(s(4.0)).child(field(&x.ext, window, cx).h(s(26.0)).w(s(130.0)).flex_none()).child(plain(("ext-ok", k), "追加").h(s(26.0)).on_click(cx.listener(|m, _, _, cx| m.add_ext(cx)))).into_any_element()
            } else {
                plain(("ext-add", k), "＋ 追加").h(s(26.0)).rounded(s(13.0)).on_click(cx.listener(move |m, _, w, cx| {
                    if let Some(x) = &mut m.setup {
                        x.ext_for = Some(k);
                        x.ext.update(cx, |i, cx| i.set_text("", cx));
                        let f = x.ext.read(cx).focus.clone();
                        w.focus(&f, cx);
                    }
                    cx.notify();
                })).into_any_element()
            };
            let changed = self.set.kinds.contains_key(filter::KIND_IDS[k]);
            div().px(s(8.0)).flex().items_start().gap(s(8.0))
                .child(div().w(s(100.0)).h(s(26.0)).flex_none().flex().items_center().gap(s(8.0)).child(div().size(s(10.0)).rounded(px(2.0)).bg(rgb(color))).child(filter::KINDS[k]))
                .child(div().flex_1().min_w_0().flex().flex_wrap().gap(s(6.0)).children(chips).child(add))
                .child(setup::way(icon_button(("ext-first", k), "undo", "初期の拡張子に戻す", false).border_1().border_color(rgba(0))).when(!changed, |d| d.opacity(0.35)).on_click(cx.listener(move |m, _, _, cx| m.change_exts(|own| filter::first_exts(own, k), cx))))
        }).collect::<Vec<_>>();
        div().child(self.head_help("フィルタの拡張子", "exts-help", &[
            "「メッシュ」などのフィルタに、どの拡張子のファイルを入れるかを決めます。どれにも入らないものは「その他」です。すべてのプロジェクトで共通です。",
            "1 つの拡張子は 1 つのフィルタにだけ入ります。ほかのフィルタにあるものを追加すると、そちらから移ります。",
            "ここに追加しても、対応していない形式のサムネイルとプレビューは作りません。",
        ], cx)).children(rows)
    }

    fn part_home(&self, cx: &mut Context<Self>) -> Div {
        let (base, now) = loom_catalog::places().unwrap_or_default();
        let (open, back) = (now.clone(), base.clone());
        div()
            .child(self.head_help("個人データの保存先", "home-help", &[
                "設定、お気に入り、タグ、シェルフ、コレクション、マイフィルタ、フォルダごとの記憶を保存している場所です。自分だけのもので、プロジェクトの中には置きません。",
                "変更すると、写す → 写しが元と同じか確かめる → 切り替える、の順に進みます。元のデータは残り、サムネイルなどのキャッシュは移しません。",
            ], cx))
            .child(div().flex().items_center().gap(s(8.0)).child(mono(now.to_string_lossy().into_owned())))
            .child(div().flex().flex_wrap().gap(s(6.0))
                .child(plain("home-pick", "変更…").on_click(cx.listener(|m, _, w, cx| m.pick_home(w, cx))))
                .child(plain("home-open", "エクスプローラーで表示").on_click(move |_, _, cx| cx.reveal_path(&open)))
                .when(now != base, |d| d.child(plain("home-back", "既定の場所に戻す…").on_click(cx.listener(move |m, _, w, cx| m.offer_home(&back, w, cx))))))
    }

    /// In place of everything else while the data cannot be found.
    pub(super) fn homeless_view(&self, why: &str, cx: &mut Context<Self>) -> Div {
        let t = th();
        div().size_full().flex().flex_col().items_center().justify_center().bg(rgb(t.pane)).p(s(16.0)).child(
            div().w_full().max_w(s(560.0)).flex().flex_col().gap(s(10.0))
                .child(band("個人データの保存先が見つかりません").px(s(12.0)))
                .child(mono(why.to_string()).flex_none())
                .child("ドライブが外れているか、フォルダが移動された可能性があります。空の設定で上書きしないよう、何も読み書きせずに待っています。")
                .child(div().flex().flex_wrap().gap(s(6.0))
                    .child(strong("home-again", "もう一度確かめる").on_click(cx.listener(|m, _, w, cx| m.reload_settings(w, cx))))
                    .child(plain("home-find", "データのある場所を選ぶ…").on_click(cx.listener(|m, _, w, cx| m.pick_home(w, cx))))
                    .child(plain("home-first", "既定の場所を使う").on_click(cx.listener(|m, _, w, cx| m.go_home(w, cx)))))
                .child(say(format!("「既定の場所を使う」では、{} に残っているデータ（保存先を移す前のもの）で始めます。見つからない場所のデータには触れません。", loom_catalog::first_place().unwrap_or_default().display()))),
        )
    }

    pub(super) fn go_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match loom_catalog::first_place().and_then(|b| use_home(&b, &b)) {
            Ok(()) => self.reload_settings(window, cx),
            Err(e) => self.error = Some(format!("{e:#}")),
        }
        cx.notify();
    }

    // ---- index ----

    pub(super) fn weigh_caches(&mut self, cx: &mut Context<Self>) {
        let job = cx.background_executor().spawn(async { loom_catalog::caches() });
        cx.spawn(async move |this, cx| {
            let r = job.await;
            let _ = this.update(cx, |m, cx| {
                match (r, &mut m.setup) {
                    (Ok(v), Some(x)) => x.caches = Some(v),
                    (Err(e), _) => m.error = Some(format!("{e:#}")),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn exclude_typed(&mut self, cx: &mut Context<Self>) {
        let Some(x) = &self.setup else { return };
        let v = x.skip.read(cx).text().trim().to_string();
        x.skip.clone().update(cx, |i, cx| i.set_text("", cx));
        self.exclude(vec![v], cx);
    }

    /// Names, or paths from the root that start with `/`.
    pub(super) fn exclude(&mut self, new: Vec<String>, cx: &mut Context<Self>) {
        let Some(x) = &mut self.setup else { return };
        let mut all = false;
        let r = x.excluded.edit(|e| {
            let n = e.names.len();
            for v in new.into_iter().map(|v| v.replace('\\', "/")).filter(|v| !v.trim_matches(['/', ' ']).is_empty()) {
                if loom_catalog::hides_all(&v) {
                    all = true;
                } else if !e.names.iter().any(|o| o.to_lowercase() == v.to_lowercase()) {
                    e.names.push(v);
                }
            }
            (e.names.len() > n).then_some(())
        });
        if self.kept(r, cx).is_some() {
            self.note = None;
            self.excluded_changed(cx);
        }
        if all {
            self.note = Some("* だけでは、すべてが除外されてしまうので追加しませんでした".into());
            cx.notify();
        }
    }

    fn excluded_changed(&mut self, cx: &mut Context<Self>) {
        if let (Some(o), Some(x)) = (&mut self.open, &self.setup) {
            o.project.exclude = x.excluded.names.clone();
            o.project.exclude_file = x.excluded.file.clone();
            o.engine.exclude(&o.project);
        }
        cx.notify();
    }

    pub(super) fn show_hidden(&mut self, on: bool, cx: &mut Context<Self>) {
        (self.set.hidden, self.outside.hidden) = (on, on);
        if let Some(o) = &mut self.open {
            o.project.hidden = on;
            o.engine.exclude(&o.project);
            self.outside.refresh(|r| o.project.abs(r));
        }
        self.save_set(cx);
        cx.notify();
    }

    pub(super) fn include(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(x) = &mut self.setup else { return };
        let r = x.excluded.edit(|e| {
            let i = e.names.iter().position(|n| n == name)?;
            Some(e.names.remove(i))
        });
        if self.kept(r, cx).is_some() {
            self.excluded_changed(cx);
        }
    }

    /// The text file with more of what is left out, or none.
    pub(super) fn exclude_by(&mut self, file: Option<PathBuf>, cx: &mut Context<Self>) {
        let (Some(o), Some(x)) = (&self.open, &mut self.setup) else { return };
        let file = file.map(|p| o.project.rel(&p));
        let r = x.excluded.edit(|e| (e.file != file).then(|| e.file = file));
        if self.kept(r, cx).is_some() {
            self.setup.as_mut().unwrap().list_lost = false;
            self.excluded_changed(cx);
        }
    }

    /// One to begin with, in the project's own folder. It only explains itself.
    pub(super) fn new_list(&mut self, cx: &mut Context<Self>) -> Option<PathBuf> {
        let p = self.open.as_ref()?.project.root.join(LIST);
        let made = std::fs::File::options().write(true).create_new(true).open(&p).and_then(|mut f| std::io::Write::write_all(&mut f, LIST_TEXT.as_bytes()));
        match made {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => {
                self.error = Some(format!("{LIST} を作れません: {e}"));
                cx.notify();
                return None;
            }
            // One that is there already is used as it is.
            _ => {}
        }
        self.exclude_by(Some(p.clone()), cx);
        Some(p)
    }

    fn pick_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("除外を書いたテキストファイルを選ぶ".into()) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(p))) = rx.await {
                let _ = this.update(cx, |m, cx| m.exclude_by(p.into_iter().next(), cx));
            }
        })
        .detach();
    }

    fn part_list(&self, cx: &mut Context<Self>) -> Div {
        let t = th();
        let (Some(o), Some(x)) = (&self.open, &self.setup) else { return div() };
        let file = x.excluded.file.as_ref().map(|f| (o.project.abs(f), o.project.display_path(f, false)));
        let row = div().flex().flex_wrap().items_center().gap(s(6.0));
        let row = match file {
            None => row.child(plain("list-pick", "ファイルを選ぶ…").on_click(cx.listener(|m, _, w, cx| m.pick_list(w, cx))))
                .child(plain("list-new", "新しく作る").on_click(cx.listener(|m, _, _, cx| if let Some(p) = m.new_list(cx) { cx.open_with_system(&p) }))),
            Some((p, shown)) => row.child(icon("file", 13.0, t.dim)).child(text(shown).flex_1().min_w(s(120.0)))
                .when(x.list_lost, |d| d.child(div().flex_none().text_size(s(t.size_small)).text_color(rgb(t.warn)).child("見つかりません")))
                .when(!x.list_lost, |d| d.child(setup::way(button("list-open", "開く")).on_click(move |_, _, cx| cx.open_with_system(&p))))
                .child(setup::way(button("list-pick", "選び直す…")).on_click(cx.listener(|m, _, w, cx| m.pick_list(w, cx))))
                .child(setup::way(icon_button("list-off", "close", "使うのをやめる（ファイルは残ります）", false).border_1().border_color(rgba(0))).on_click(cx.listener(|m, _, _, cx| m.exclude_by(None, cx)))),
        };
        div().mt(s(8.0)).flex().flex_col().gap(s(4.0))
            .child(div().flex().items_center().gap(s(4.0)).child(div().px(s(8.0)).child("テキストファイルで指定"))
                .child(self.help("list-help", "テキストファイルで指定", &[".gitignore と同じ書き方のテキストファイルを使えます。.gitignore や .p4ignore を、そのまま選ぶこともできます。", "1 行に 1 つ書きます。# で始まる行は説明です。", "Saved/ は、どこにあるその名前のフォルダも、中身ごと除外します。先頭に / を付けると、そのファイルがあるフォルダからの場所になります。", "* ? [0-9] ** が使えます。! で始まる行は、除外したものを元に戻します（除外したフォルダの中のものは戻せません）。", "ファイルを保存すると、数秒で一覧に反映されます。上で追加した名前とは、両方が効きます。"], cx)))
            .child(row.px(s(8.0)))
    }

    fn pick_excluded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: true, prompt: Some("除外するフォルダを選ぶ".into()) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(p))) = rx.await {
                let _ = this.update(cx, |m, cx| {
                    let Some(o) = &m.open else { return };
                    let v: Vec<_> = p.iter().map(|p| o.project.rel(p)).filter(|r| !outside(r) && !r.is_empty()).map(|r| format!("/{r}")).collect();
                    if v.is_empty() {
                        m.note = Some("除外できるのは、プロジェクトの中のフォルダだけです".into());
                        return cx.notify();
                    }
                    m.exclude(v, cx)
                });
            }
        })
        .detach();
    }

    fn delete_cache(&mut self, key: String, cx: &mut Context<Self>) {
        if self.open.as_ref().is_some_and(|o| o.project.key() == key) {
            return;
        }
        if let Some(x) = &mut self.setup {
            x.doomed = None;
        }
        let job = cx.background_executor().spawn(async move { drop_cache_of(&key) });
        cx.spawn(async move |this, cx| {
            let r = job.await;
            let _ = this.update(cx, |m, cx| {
                match r {
                    Ok(()) => m.note = Some("キャッシュを削除しました。タグなどの個人データはそのままです".into()),
                    Err(e) => m.error = Some(format!("{e:#}")),
                }
                m.weigh_caches(cx);
            });
        })
        .detach();
    }

    fn part_exclude(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let (Some(o), Some(x)) = (&self.open, &self.setup) else { return div() };
        let rows: Vec<_> = x.excluded.names.iter().enumerate().map(|(i, n)| {
            let name = n.clone();
            div().h(s(30.0)).px(s(8.0)).flex().items_center().gap(s(8.0)).child(icon(if n.contains('/') { "folder-line" } else { "file" }, 13.0, t.dim)).child(text(n.clone()).flex_1().min_w_0())
                .child(setup::way(icon_button(("include", i), "close", "除外をやめる", false).border_1().border_color(rgba(0))).on_click(cx.listener(move |m, _, _, cx| m.include(&name, cx))))
        }).collect();
        let none = rows.is_empty().then(|| say("まだありません").px(s(8.0)));
        let shared = (!o.project.shared.ignore.is_empty()).then(|| say(format!("プロジェクトの共有設定でも除外しています: {}", o.project.shared.ignore.join("、"))).px(s(8.0)));
        div()
            .child(self.head_in("除外するフォルダと名前", "exclude-help", &["除外したものは、自分の一覧にも検索にも出なくなります。ファイルやタグは消えず、除外をやめると元どおりに出ます。", "名前を追加すると、同じ名前のファイルとフォルダをすべて除外します。", "ワイルドカードが使えます。* は何文字でも、? は 1 文字に当てはまります（例: *.tmp、*_backup*、v??）。", "/ を入れると、プロジェクトのルートからの場所になります。** は、何階層でも当てはまります（例: /Env/*/Old、/Env/**/*.bak）。", "最初から除外しているものはありません。Windows で「隠しファイル」になっているもの（.git など）は、除外とは別に、「表示」の「隠しファイルとフォルダを表示」がオフのあいだ出しません。"], true, cx))
            .children(rows).children(none).children(shared)
            .child(div().flex().flex_wrap().items_center().gap(s(6.0)).child(field(&x.skip, window, cx)).child(plain("exclude", "名前を追加").on_click(cx.listener(|m, _, _, cx| m.exclude_typed(cx)))).child(plain("exclude-dir", "フォルダを選ぶ…").on_click(cx.listener(|m, _, w, cx| m.pick_excluded(w, cx)))))
            .child(self.part_list(cx))
    }

    fn part_again(&self, cx: &mut Context<Self>) -> Div {
        if self.open.is_none() {
            return div();
        }
        div()
            .child(self.head_in("ファイル一覧とサムネイル", "again-help", &["再読み込み: ファイルの一覧を、フォルダからもう一度読み込みます。", "サムネイルの再生成: いま開いているプロジェクトのサムネイルを、すべて生成し直します。少し時間がかかりますが、その間も使えます。", "どちらも、タグ・お気に入りなどは消えません。"], true, cx))
            .child(div().flex().flex_wrap().items_center().gap(s(6.0))
                .child(plain("index-again", "再読み込み").on_click(cx.listener(|m, _, _, cx| {
                    if let Some(o) = &m.open {
                        o.engine.rebuild();
                        m.note = Some(READING.into());
                    }
                    cx.notify();
                })))
                .child(plain("pictures-again", "サムネイルの再生成").on_click(cx.listener(|m, _, w, cx| {
                    if let Some(o) = &m.open {
                        o.engine.remake_pictures();
                        m.images.clear(w);
                        m.note = Some(MAKING.into());
                    }
                    cx.notify();
                }))))
    }

    fn part_caches(&self, cx: &mut Context<Self>) -> Div {
        let t = th();
        let Some(x) = &self.setup else { return div() };
        let own = self.open.as_ref().map_or(String::new(), |o| o.project.key());
        let total = x.caches.as_ref().map(|v| v.iter().map(|c| c.size).sum::<u64>());
        let caches: Vec<_> = x.caches.iter().flatten().enumerate().map(|(i, c)| {
            let (here, sure) = (c.key == own, x.doomed.as_ref() == Some(&c.key));
            // The end is a number that keeps projects of the same name apart.
            let name = c.key.rsplit_once('_').map_or(c.key.as_str(), |k| k.0).to_string();
            let place = self.recent.roots.iter().find(|r| loom_catalog::is_key_of(&c.key, r)).or(c.place.as_ref()).map_or_else(|| format!("場所は不明（番号 {}）", c.key.rsplit_once('_').map_or("", |k| k.1)), |r| r.display().to_string());
            let (ask, drop) = (c.key.clone(), c.key.clone());
            div().min_h(s(32.0)).px(s(8.0)).flex().flex_wrap().items_center().gap(s(8.0)).child(div().flex_1().min_w(s(160.0)).child(text(name)).child(say(place))).when(here, |d| d.child(div().flex_none().text_size(s(t.size_small)).text_color(rgb(t.heading)).child("いま開いています")))
                .child(div().flex_none().font(t.mono.clone()).text_size(s(t.size_small)).quiet(t.dim).child(listing::file_size(c.size)))
                .when(!here && !sure, |d| d.child(setup::way(button(("cache", i), "削除…")).on_click(cx.listener(move |m, _, _, cx| {
                    m.setup.as_mut().unwrap().doomed = Some(ask.clone());
                    cx.notify();
                }))))
                .when(sure, |d| d.child(setup::way(button("cache-sure", "削除する").border_color(rgb(t.warn))).on_click(cx.listener(move |m, _, _, cx| m.delete_cache(drop.clone(), cx))))
                    .child(setup::way(button("cache-stop", "やめる")).on_click(cx.listener(|m, _, _, cx| {
                        m.setup.as_mut().unwrap().doomed = None;
                        cx.notify();
                    }))))
        }).collect();
        div()
            .child(self.head_help("キャッシュ", "cache-help", &["ファイルの一覧とサムネイルです。削除しても、次にプロジェクトを開いたときに、もう一度読み込んで生成します。タグ・お気に入り・シェルフなどは消えません。", "いま開いているプロジェクトの分は、上の「再読み込み」と「サムネイルの再生成」を使ってください。"], cx))
            .child(div().px(s(8.0)).child(match total { Some(n) => format!("使用量の合計: {}", listing::file_size(n)), None => "使用量を調べています…".into() }))
            .children(caches)
    }
}
