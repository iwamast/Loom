//! The list of projects: in the settings, where they are taken out of it, and while none is open.
use super::frame::{button, text, tip};
use super::setup::{plain, say, way};
use super::*;
use loom_catalog::{folder_name, name_at};
use std::path::Path;

/// Rows that are seen at once in the settings; the half one tells that there are more.
const ROWS: f32 = 5.5;
const ROW: f32 = 46.0;
/// Local disks answer before this, and nothing flickers.
const SLOW: Duration = Duration::from_millis(400);

#[derive(Default)]
pub(super) struct Projects {
    /// What they are called. Nothing for a folder that is not there, no entry as long as that is not known.
    pub names: HashMap<PathBuf, Option<String>>,
    slow: bool,
    looking: Option<Task<()>>,
    /// Taken out since the settings were opened, the last one at the end.
    pub taken: Vec<Taken>,
    /// The one that is being opened.
    pub opens: Option<PathBuf>,
    /// The one that should have been opened at first, and is not there.
    pub lost: Option<PathBuf>,
    /// The open one is being looked for.
    pub following: bool,
}

pub(super) struct Taken {
    root: PathBuf,
    name: String,
    at: usize,
    /// It was open, or about to be.
    open: bool,
}

impl Main {
    /// Asks the disks for the projects of the list. One that does not answer keeps nobody waiting, not even the others.
    pub(super) fn look_for_projects(&mut self, cx: &mut Context<Self>) {
        let roots = self.recent.roots.clone();
        self.projects.names.retain(|r, _| roots.contains(r));
        self.projects.slow = false;
        let mut drives: HashMap<_, Vec<PathBuf>> = HashMap::new();
        for r in roots {
            drives.entry(r.components().next().map(|c| c.as_os_str().to_owned())).or_default().push(r);
        }
        let (tx, mut rx) = unbounded();
        for v in drives.into_values() {
            let tx = tx.clone();
            std::thread::spawn(move || v.into_iter().all(|r| {
                let n = name_at(&r);
                tx.unbounded_send((r, n)).is_ok()
            }));
        }
        drop(tx);
        self.projects.looking = Some(cx.spawn(async move |this, cx| {
            let mut slow = cx.background_executor().timer(SLOW).fuse();
            loop {
                let found = futures::select_biased! {
                    f = rx.next() => match f { Some(f) => Some(f), None => break },
                    _ = slow => None,
                };
                let r = this.update(cx, |m, cx| {
                    match found {
                        Some((r, n)) => drop(m.projects.names.insert(r, n)),
                        None => m.projects.slow = true,
                    }
                    cx.notify();
                });
                if r.is_err() {
                    break;
                }
            }
        }));
    }

    pub(super) fn is_open(&self, root: &Path) -> bool {
        self.open.as_ref().is_some_and(|o| o.project.root == root)
    }

    fn project_name(&self, root: &Path) -> String {
        match &self.open {
            Some(o) if o.project.root == root => o.project.name.clone(),
            _ => self.projects.names.get(root).cloned().flatten().unwrap_or_else(|| folder_name(root)),
        }
    }

    /// Why the open project cannot be closed now.
    pub(super) fn held(&self) -> Option<&'static str> {
        if self.busy() {
            Some("ファイルの処理が終わってから外してください")
        } else if self.ue.taking() {
            Some("UE マテリアルの取得が終わるか、中止してから外してください")
        } else if self.packing.get() {
            Some(words::PACK_FIRST_UNLIST)
        } else {
            None
        }
    }

    /// Takes a project out of the list. Its files, what belongs to the user, and its cache stay.
    pub(super) fn unlist(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let here = self.is_open(root);
        if let Some(why) = self.held().filter(|_| here) {
            self.note = Some(why.into());
            return;
        }
        let name = self.project_name(root);
        match self.recent.remove(root) {
            Err(e) => self.error = Some(format!("一覧を保存できません: {e:#}")),
            // Another window was faster.
            Ok(None) => {}
            Ok(Some(at)) => {
                let coming = self.projects.opens.as_deref() == Some(root);
                if coming {
                    self.opening += 1;
                    self.projects.opens = None;
                }
                if here {
                    self.close_project(window, cx);
                }
                (self.error, self.note) = (None, Some(format!("「{name}」を一覧から外しました")));
                self.projects.taken.push(Taken { root: root.into(), name, at, open: here || coming });
            }
        }
    }

    /// The last one that was taken out, back to its place.
    pub(super) fn list_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let Some(t) = self.projects.taken.pop() else { return };
        if let Err(e) = self.recent.restore(&t.root, t.at) {
            self.error = Some(format!("一覧を保存できません: {e:#}"));
            self.projects.taken.push(t);
            return;
        }
        (self.error, self.note) = (None, Some(format!("「{}」を一覧に戻しました", t.name)));
        self.look_for_projects(cx);
        // Not in place of another one that was opened since.
        if t.open && self.open.is_none() && self.projects.opens.is_none() {
            self.open_project(t.root, window, cx);
        }
    }

    /// As at the start of the app, without any project.
    pub(super) fn close_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_project(window, cx);
        // Another one may be on its way: not any more.
        self.opening += 1;
        self.projects.opens = None;
        self.prefs = Prefs::default();
        self.saved = self.prefs.clone();
        self.tabs = work::Tabs::load(&self.prefs);
        self.sync_search(cx);
        (self.marks, self.naming, self.side_at) = (Marks::default(), None, None);
        self.forget_places();
        self.expanded.clear();
        self.take_ends();
        self.fill_setup(cx);
        self.fill_ends(cx);
        self.relist();
        window.set_window_title("Loom");
        self.name_icon();
    }

    /// Name and place, and whether the folder is there. `narrow`: that takes room from the place, not from the name.
    fn project_line(&self, root: &Path, narrow: bool) -> Div {
        let t = th();
        let state = match self.projects.names.get(root) {
            _ if self.is_open(root) => Some(("いま開いています", t.heading)),
            Some(None) => Some(("見つかりません", t.warn)),
            None if self.projects.slow => Some(("確認中…", t.dim)),
            _ => None,
        };
        let state = state.map(|(what, c)| div().flex_none().text_size(s(t.size_small)).text_color(rgb(c)).child(what));
        let (below, beside) = if narrow { (state, None) } else { (None, state) };
        let place = text(root.display().to_string()).flex_1().min_w_0().text_size(s(t.size_small)).quiet(t.dim);
        div().flex_1().min_w_0().flex().items_center().gap(s(8.0))
            .child(div().flex_1().min_w_0().child(text(self.project_name(root))).child(div().flex().gap(s(8.0)).children(below).child(place)))
            .children(beside)
    }

    pub(super) fn part_projects(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let narrow = self.pane_room(window) < 560.0;
        let rows: Vec<_> = self.recent.roots.iter().enumerate().map(|(i, r)| {
            let (root, full) = (r.clone(), r.display().to_string());
            let why = self.held().filter(|_| self.is_open(r));
            let old = r.clone();
            let take = self.is_open(r).then(|| way(button(("take", i), words::MOVED_TAKE_BUTTON)).when_some(why, |d, why| d.opacity(0.35).tooltip(tip(why))).on_click(cx.listener(|m, _, w, cx| if m.held().is_none() { m.show_heirs(w, cx) })));
            let find = (!self.is_open(r) && self.projects.names.get(r).is_some_and(|n| n.is_none())).then(|| way(button(("find", i), words::MOVED_PICK_BUTTON)).on_click(cx.listener(move |m, _, w, cx| m.pick_moved(old.clone(), w, cx))));
            div().id(("project", i)).flex_none().h(s(ROW)).px(s(8.0)).flex().items_center().gap(s(8.0))
                .child(self.project_line(r, narrow).id(("project-line", i)).tooltip(tip(full)))
                .children(take.map(|d| d.debug_selector(move || format!("take-{i}")))).children(find)
                .child(way(button(("unlist", i), "一覧から外す").debug_selector(move || format!("unlist-{i}"))).when_some(why, |d, why| d.opacity(0.35).tooltip(tip(why)))
                    .on_click(cx.listener(move |m, _, w, cx| m.unlist(&root, w, cx))))
        }).collect();
        let none = rows.is_empty().then(|| say("まだありません").px(s(8.0)));
        let back = self.projects.taken.last().map(|x| {
            div().px(s(8.0)).min_h(s(36.0)).flex().items_center().gap(s(8.0)).rounded(s(t.r_button)).bg(rgb(t.band))
                .child(text(format!("「{}」を一覧から外しました", x.name)).flex_1().min_w_0())
                .child(plain("list-again", "元に戻す").debug_selector(|| "list-again".into()).on_click(cx.listener(|m, _, w, cx| m.list_again(w, cx))))
        });
        // Above the list, which may be higher than what is seen of the page.
        div()
            .child(self.head_help("登録したプロジェクト", "projects-help", &[
                "開いたことのあるプロジェクトです。「一覧から外す」を押すと、この一覧と、右上のプロジェクトのメニューに出なくなります。",
                "プロジェクトのフォルダと中のファイル、タグ・お気に入りなどの個人データ、キャッシュは消えません。同じフォルダをもう一度開くと、元どおりに使えます。",
                "いま開いているプロジェクトを外すと、プロジェクトを閉じます。",
                "プロジェクトのフォルダを移動したり、名前を変えたりしたときは、自動で見つけて開きます。別のドライブへ移したときは、開いたときに聞きます。",
                "「前のデータを引き継ぐ…」では、ほかの場所にあったプロジェクトのタグなどを、いま開いているプロジェクトへ写せます。今のデータは、別の名前で残します。",
                "キャッシュも消すときは、下の「キャッシュ」から削除します。",
            ], cx))
            .children(back)
            .child(div().id("projects").debug_selector(|| "projects".into()).max_h(s(ROW * ROWS)).overflow_y_scroll().flex().flex_col().children(rows))
            .children(none)
    }

    /// While no project is open.
    pub(super) fn welcome(&self, cx: &mut Context<Self>) -> Div {
        let t = th();
        let hint = if self.projects.opens.is_some() { "開いています…" } else { "プロジェクトのフォルダを選んでください" };
        let rows: Vec<_> = self.recent.roots.iter().enumerate().map(|(i, r)| {
            let (root, old) = (r.clone(), r.clone());
            let find = self.projects.names.get(r).is_some_and(|n| n.is_none()).then(|| way(button(("known-find", i), words::MOVED_PICK_BUTTON)).flex_none().ml(s(10.0)).on_click(cx.listener(move |m, _, w, cx| {
                cx.stop_propagation();
                m.pick_moved(old.clone(), w, cx);
            })));
            way(div().id(("known", i)).debug_selector(move || format!("known-{i}"))).flex_none().h(s(ROW)).px(s(10.0)).flex().items_center().rounded(s(t.r_button)).border_1().border_color(rgba(0)).cursor_pointer().group(LIT).hover(|x| x.bg(rgb(t.band)))
                .tooltip(tip(r.display().to_string())).child(self.project_line(r, false)).children(find)
                .on_click(cx.listener(move |m, _, w, cx| m.open_project(root.clone(), w, cx)))
        }).collect();
        let list = (!rows.is_empty()).then(|| div().id("known").w_full().max_w(s(560.0)).min_h_0().flex_shrink(1.0).overflow_y_scroll().flex().flex_col().text_color(rgb(t.item)).children(rows));
        div().size_full().p(s(20.0)).flex().flex_col().gap(s(12.0)).items_center().justify_center().bg(rgb(t.pane)).quiet(t.dim).children(self.lost_line(cx)).child(div().flex_none().child(hint))
            .child(button("pick", "フォルダを開く…").on_click(cx.listener(|m, _, w, cx| m.pick_folder(w, cx))))
            .children(list)
    }
}
