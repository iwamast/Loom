//! The settings, in a tab of their own. Every change counts and is saved at once.
use super::dialog::tick_box;
use super::frame::{button, icon_button, text};
use super::sidebar::Section;
use super::*;
use crate::keys::{FIXED, GROUPS, Refused, command, written};
use crate::settings::{Look, Settings};
use crate::theme::{self, ACCENTS, CORNERS, DENSITIES, FONTS, SCALES, SCENES, TINTS};
use clio_catalog::{Cache, Excluded, Seen};

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Page {
    Project,
    General,
    Look,
    Sections,
    Menus,
    Keys,
}

pub(super) const PAGES: [(Page, &str); 6] = [(Page::Project, "プロジェクト"), (Page::General, "一般"), (Page::Look, "テーマ"), (Page::Sections, "表示"), (Page::Menus, "右クリックメニュー"), (Page::Keys, "ショートカット")];

/// Lists on these pages that are put in order.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Order {
    Columns,
    Sections,
}

/// A line of such a list that is pressed or being moved.
pub(super) struct RowDrag {
    list: Order,
    id: &'static str,
    from: Point<Pixels>,
    /// It has been moved: letting go does not tick it.
    moved: bool,
    own: usize,
    /// The place it would come before. Nothing while it would stay where it is.
    to: Option<usize>,
}

pub(super) struct Setup {
    pub front: bool,
    pub page: Page,
    /// The command that waits for its new key, and what had the keyboard before.
    record: Option<(&'static str, Option<FocusHandle>)>,
    /// Command, key, and the command that has the key already; none if it is one of the basics.
    pub clash: Option<(&'static str, String, Option<&'static str>)>,
    pub name: Entity<input::TextInput>,
    pub variable: Entity<input::TextInput>,
    pub skip: Entity<input::TextInput>,
    /// An extension for the filter with this number.
    pub ext: Entity<input::TextInput>,
    pub ext_for: Option<usize>,
    pub menus: super::editor::Menus,
    pub excluded: Store<Excluded>,
    /// The ends of the names of textures.
    pub ends: Vec<super::ends::Line>,
    /// Its text file is not there.
    pub list_lost: bool,
    pub caches: Option<Vec<Cache>>,
    /// The cache that is about to be deleted.
    pub doomed: Option<String>,
    scroll: ScrollHandle,
    row: Option<RowDrag>,
    /// Where the lines of these lists are.
    places: Rc<RefCell<Vec<(Order, Bounds<Pixels>)>>>,
    /// From one line to the next, for the columns and the rest.
    steps: HashMap<bool, Pixels>,
}

impl Setup {
    pub fn inputs(&self) -> impl Iterator<Item = &Entity<input::TextInput>> {
        [&self.name, &self.variable, &self.skip, &self.ext, &self.menus.name].into_iter().chain(self.ends.iter().map(|l| &l.input))
    }

    pub fn recording(&self) -> bool {
        self.record.is_some()
    }

    pub fn typing(&self, window: &Window, cx: &App) -> bool {
        self.inputs().any(|i| i.read(cx).focus.is_focused(window))
    }
}

/// Reached with the Tab key, pressed with Enter and Space, and marked while the keyboard is there. Needs a border.
pub(super) fn way(d: Stateful<Div>) -> Stateful<Div> {
    d.tab_index(0).focus_visible(|x| x.border_color(rgb(th().focus)))
}

/// Above each part of a page: larger than what it is about, and much nearer to it than to what comes before.
pub(super) fn head(title: impl Into<SharedString>) -> Div {
    let t = th();
    div().flex_none().flex().items_center().gap(s(8.0)).min_h(s(26.0)).mt(s(20.0)).text_size(s(15.0)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.strong)).child(text(title).min_w_0())
}

/// On pages whose parts belong to no larger ones a line says where each begins.
pub(super) fn lined(d: Div) -> Div {
    d.mt(s(16.0)).pt(s(12.0)).border_t_1().border_color(rgb(th().raised_edge))
}

/// Whether the parts of a page belong to larger ones.
fn chapters(p: Page) -> bool {
    matches!(p, Page::Look | Page::Sections)
}

/// Several parts that belong together.
fn chapter(title: &'static str, parts: Div) -> Div {
    let t = th();
    div().mt(s(24.0)).flex().flex_col()
        .child(div().flex().items_center().gap(s(10.0)).text_size(s(t.size)).font_weight(FontWeight::BOLD).text_color(rgb(t.heading)).child(div().flex_none().child(title)).child(div().flex_1().h(px(1.0)).bg(rgb(t.raised_edge))))
        .child(parts.flex().flex_col().gap(s(8.0)).mt(s(-8.0)))
}

/// What puts everything above it back.
pub(super) fn at_end(b: Stateful<Div>) -> Div {
    div().flex().justify_end().child(b)
}

pub(super) fn say(t: impl Into<SharedString>) -> Div {
    div().text_size(s(th().size_small)).quiet(th().dim).child(t.into())
}

/// A line with a box to tick.
pub(super) fn tick(id: impl Into<ElementId>, name: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    let t = th();
    way(div().id(id).min_h(s(32.0)).px(s(8.0)).flex().items_center().gap(s(8.0)).rounded(s(t.r_button)).border_1().border_color(rgba(0)).cursor_pointer().group(LIT).hover(|x| x.bg(rgb(t.band))).child(tick_box(on)).child(div().flex_1().min_w_0().child(name.into())))
}

pub(super) fn strong(id: &'static str, label: impl Into<SharedString>) -> Stateful<Div> {
    let t = th();
    way(button(id, label).h(s(28.0)).px(s(14.0)).bg(rgb(t.selected)).border_color(rgb(t.accent)).text_color(rgb(t.strong)))
}

pub(super) fn plain(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    way(button(id, label).h(s(28.0)).px(s(12.0)))
}

pub(super) fn field(i: &Entity<input::TextInput>, window: &Window, cx: &App) -> Div {
    let t = th();
    let on = i.read(cx).focus.is_focused(window);
    div().flex_1().min_w(s(120.0)).max_w(s(420.0)).h(s(28.0)).px(s(8.0)).rounded(s(t.r_button)).bg(rgb(t.field)).border_1().border_color(rgb(if on { t.focus } else { t.raised_edge })).child(i.clone())
}

/// A box of the settings, reached with the Tab key.
pub(super) fn new_input(hint: &'static str, cx: &mut Context<Main>) -> Entity<input::TextInput> {
    let i = cx.new(input::TextInput::new);
    i.update(cx, |i, _| {
        i.placeholder = hint.into();
        i.focus = i.focus.clone().tab_index(0).tab_stop(true);
    });
    cx.subscribe(&i, |_, _, _: &input::Changed, cx| cx.notify()).detach();
    i
}

/// One of several things to choose from.
fn card(id: impl Into<ElementId>, on: bool) -> Stateful<Div> {
    let t = th();
    way(div().id(id).rounded(s(t.r_band)).border_1().border_color(rgb(if on { t.accent } else { t.raised_edge })).cursor_pointer().when(on, |d| d.bg(rgb(t.selected))).when(!on, |d| d.group(LIT).hover(|x| x.bg(rgb(t.band)))))
}

fn named(id: impl Into<ElementId>, on: bool, name: impl Into<SharedString>, note: Option<SharedString>) -> Stateful<Div> {
    named_in(id, on, true, name, note)
}

fn named_in(id: impl Into<ElementId>, on: bool, can: bool, name: impl Into<SharedString>, note: Option<SharedString>) -> Stateful<Div> {
    let t = th();
    // As wide as its text at least, with room for the sign whether it is there or not, so that nothing moves.
    card(id, on).flex_auto().max_w_full().min_w(s(100.0)).px(s(10.0)).py(s(6.0))
        .child(div().flex().items_center().gap(s(6.0)).text_color(rgb(if on { t.strong } else { t.item })).child(text(name)).when(on || can, |d| d.child(div().flex_none().when(!on, |d| d.invisible()).child("✓"))))
        .children(note.map(|n| div().text_size(s(t.size_small)).quiet(if on { t.dim_on } else { t.dim }).child(n)))
}

fn cards() -> Div {
    div().flex().flex_wrap().gap(s(8.0))
}

/// The background of the window. A scene brings an accent, which goes with it unless the user has chosen another one since.
fn put_scene(l: &mut Look, gradient: bool, scene: &str) {
    let own = |l: &Look| theme::scene(l).map(|c| c[0]);
    if own(l) == Some(l.accent) {
        l.accent = crate::settings::ACCENT;
    }
    (l.gradient, l.scene) = (gradient, scene.into());
    l.accent = own(l).unwrap_or(l.accent);
}

/// In the middle. The lists of the menus need more room: they begin where all pages do, and go on to the right.
fn across(page: Page, narrow: bool, child: Div) -> Div {
    let menus = page == Page::Menus;
    div().w_full().flex().px(s(if narrow { 12.0 } else { 24.0 })).child(div().flex_1())
        .child(div().w(s(760.0)).min_w_0().flex_shrink(1.0).when(menus, |d| d.flex_grow(1.0)).child(child.w_full().max_w(s(if menus { 1000.0 } else { 760.0 }))))
        .when(!menus, |d| d.child(div().flex_1()))
}

impl Main {
    /// A title with its explanation behind the "?" at the right end.
    pub(super) fn head_help(&self, title: &'static str, id: &'static str, lines: &[&str], cx: &mut Context<Self>) -> Div {
        self.head_in(title, id, lines, false, cx)
    }

    /// `here`: it is about the open project only, among others that are about all.
    pub(super) fn head_in(&self, title: &'static str, id: &'static str, lines: &[&str], here: bool, cx: &mut Context<Self>) -> Div {
        let t = th();
        let whole = self.setup.as_ref().is_some_and(|x| chapters(x.page));
        let mark = here.then(|| div().flex_none().px(s(7.0)).py(s(1.0)).rounded(s(t.r_button)).border_1().border_color(rgb(t.raised_edge)).text_size(s(t.size_small)).font_weight(FontWeight::NORMAL).text_color(rgb(t.item)).child("このプロジェクト"));
        let d = head(title).pr(s(4.0)).children(mark).child(div().flex_1()).child(self.help_in(id, title, lines, 320.0, true, cx));
        if whole { d } else { lined(d) }
    }

    pub(super) fn setup_front(&self) -> bool {
        self.setup.as_ref().is_some_and(|x| x.front)
    }

    /// There is only one such tab: it comes to the front.
    pub(super) fn open_setup(&mut self, page: Option<Page>, window: &mut Window, cx: &mut Context<Self>) {
        self.close_quick(cx);
        self.close_finder(cx);
        (self.menu, self.context, self.arranging, self.form) = (Menu::None, None, false, None);
        if self.setup.is_none() {
            let new = new_input;
            let ext = new("例: glb", cx);
            let (name, variable, skip) = (new("フォルダの名前", cx), new("例: TEST_PROJ", cx), new("例: backup", cx));
            let group = new("グループの名前", cx);
            let focus = group.read(cx).focus.clone();
            cx.on_blur(&focus, window, |m, _, cx| m.finish_group(true, cx)).detach();
            self.setup = Some(Setup { menus: super::editor::Menus::new(group), front: true, page: PAGES[0].0, record: None, clash: None, name, variable, skip, ext, ext_for: None, excluded: Store::default(), ends: vec![], list_lost: false, caches: None, doomed: None, scroll: ScrollHandle::new(), row: None, places: Rc::default(), steps: HashMap::new() });
            self.fill_setup(cx);
            self.fill_ends(cx);
        }
        let x = self.setup.as_mut().unwrap();
        x.front = true;
        self.ue.front = false;
        self.slides.turn();
        window.focus(&self.focus, cx);
        let page = page.unwrap_or(self.setup.as_ref().unwrap().page);
        self.turn_page(page, cx);
    }

    /// What belongs to the open project.
    pub(super) fn fill_setup(&mut self, cx: &mut Context<Self>) {
        let Some(x) = &mut self.setup else { return };
        let p = self.open.as_ref().map(|o| &o.project);
        let (e, note) = p.map_or_else(Default::default, |p| Store::load(&p.pref_dir));
        x.excluded = e;
        x.list_lost = p.zip(x.excluded.file.as_ref()).is_some_and(|(p, f)| !p.abs(f).is_file());
        (x.caches, x.doomed) = (None, None);
        let of = |f: fn(&clio_catalog::SharedConfig) -> &Option<String>| p.and_then(|p| f(&p.shared).clone()).unwrap_or_default();
        let (n, v) = (of(|s| &s.name), of(|s| &s.variable));
        x.name.update(cx, |i, cx| i.set_text(&n, cx));
        x.variable.update(cx, |i, cx| i.set_text(&v, cx));
        let weigh = x.page == Page::General;
        if note.is_some() {
            self.error = note;
        }
        if weigh {
            self.weigh_caches(cx);
        }
    }

    pub(super) fn turn_page(&mut self, page: Page, cx: &mut Context<Self>) {
        let Some(x) = &mut self.setup else { return };
        if x.page != page {
            x.scroll.set_offset(Point::default());
        }
        (x.page, x.record, x.clash, x.doomed, x.ext_for) = (page, None, None, None, None);
        if page == Page::General {
            self.weigh_caches(cx);
            self.look_for_projects(cx);
        }
        cx.notify();
    }

    /// Something among the files was asked for.
    pub(super) fn leave_setup(&mut self) {
        self.ue.front = false;
        if let Some(x) = self.setup.as_mut().filter(|x| x.front) {
            (x.front, x.record, x.clash) = (false, None, None);
        }
    }

    pub(super) fn close_setup(&mut self, cx: &mut Context<Self>) {
        if self.setup.is_some() {
            self.leaves(tabs::SETUP, usize::MAX, "設定".into(), self.setup_front());
        }
        self.leave_setup();
        self.projects.taken.clear();
        (self.setup, self.set_light) = (None, Default::default());
        cx.notify();
    }

    pub(super) fn setup_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let typing = self.setup.as_ref().is_some_and(|x| x.typing(window, cx));
        if self.composing(cx) {
            return;
        }
        match e.keystroke.key.as_str() {
            "tab" if e.keystroke.modifiers.shift => window.focus_prev(cx),
            "tab" => window.focus_next(cx),
            "escape" if self.menu != Menu::None => self.menu = Menu::None,
            "escape" if self.arranging => self.end_arranging(cx),
            k @ ("enter" | "escape") if self.setup.as_ref().is_some_and(|x| x.menus.name.read(cx).focus.is_focused(window)) => {
                self.finish_group(k == "enter", cx);
                window.focus(&self.focus, cx);
            }
            "escape" => {
                window.focus(&self.focus, cx);
                if let Some(x) = &mut self.setup {
                    (x.clash, x.doomed, x.ext_for) = (None, None, None);
                }
            }
            "enter" if self.setup.as_ref().is_some_and(|x| x.skip.read(cx).focus.is_focused(window)) => self.exclude_typed(cx),
            "enter" if self.setup.as_ref().is_some_and(|x| x.ext.read(cx).focus.is_focused(window)) => self.add_ext(cx),
            "enter" if self.setup.as_ref().is_some_and(|x| x.ends.iter().any(|l| l.input.read(cx).focus.is_focused(window))) => self.save_ends(cx),
            "enter" if typing => self.save_shared(cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn restyle(&mut self, f: impl FnOnce(&mut Look), window: &mut Window, cx: &mut Context<Self>) {
        f(&mut self.set.look);
        self.look_changed(window, cx);
        self.save_set(cx);
    }

    pub(super) fn look_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        theme::apply(&self.set.look);
        // Rows have other heights now.
        self.side_list.remeasure();
        self.ready_logged = false;
        window.refresh();
        self.redraw_models(cx);
        cx.notify();
    }

    /// Takes over what was changed in another window, before anything is changed in this one.
    pub(super) fn take_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Not in the middle of something that goes by places in the old lists.
        if self.homeless.is_some() || self.moving || self.arranging || self.context.is_some() || self.picker.is_some() {
            return;
        }
        if let Some(r) = self.recent.news() {
            self.recent = r;
            cx.notify();
        }
        if self.open.is_none() || self.setup.as_ref().is_some_and(|x| x.front && x.page == Page::General) {
            self.look_for_projects(cx);
        }
        if let Some(m) = self.menu_set.news() {
            self.menu_set = m;
            if let Some(x) = &mut self.setup {
                x.menus.forget();
            }
            cx.notify();
        }
        if let Some(s) = self.set.news() {
            self.set = s;
            if let Some(o) = &self.open {
                o.engine.dress(!self.set.gray_models);
            }
            filter::use_exts(&self.set.kinds);
            self.look_changed(window, cx);
            self.name_keys(cx);
        }
    }

    /// Texts that name a key and do not change otherwise.
    pub(super) fn name_keys(&mut self, cx: &mut Context<Self>) {
        let hint = self.set.keys.hint("タグを追加", "tag");
        self.tag_input.update(cx, |i, _| i.placeholder = hint.into());
        self.build_side();
    }

    // ---- keys ----

    pub(super) fn record(&mut self, id: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let before = window.focused(cx);
        // Away from the button, which would take Enter and Space for itself.
        window.focus(&self.focus, cx);
        if let Some(x) = &mut self.setup {
            (x.record, x.clash) = (Some((id, before)), None);
        }
        cx.notify();
    }

    /// Takes the key for the command that waits for one.
    pub(super) fn record_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(x) = self.setup.as_mut().filter(|x| x.front && x.record.is_some()) else { return false };
        cx.stop_propagation();
        let k = written(&e.keystroke);
        // Ctrl, Shift or Alt alone: more will come.
        let Some(k) = k.filter(|_| !e.is_held) else { return true };
        let Some((id, before)) = x.record.take() else { return true };
        if k != "Esc" {
            match self.set.keys.check(id, &k) {
                Ok(()) => self.set_key(id, &k, cx),
                Err(Refused::Basic) => self.setup.as_mut().unwrap().clash = Some((id, k, None)),
                Err(Refused::Used(by)) => self.setup.as_mut().unwrap().clash = Some((id, k, Some(by))),
            }
        }
        if let Some(b) = before {
            window.focus(&b, cx);
        }
        cx.notify();
        true
    }

    pub(super) fn set_key(&mut self, id: &str, key: &str, cx: &mut Context<Self>) {
        self.set.keys.set(id, key);
        if let Some(x) = &mut self.setup {
            x.clash = None;
        }
        self.name_keys(cx);
        self.save_set(cx);
    }

    // ---- drawing ----

    pub(super) fn setup_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let Some(page) = self.setup.as_ref().map(|x| x.page) else { return div() };
        let list = PAGES.iter().map(|&(p, name)| {
            way(div().id(name).h(s(32.0)).px(s(10.0)).flex().items_center().rounded(s(5.0)).border_1().border_color(rgba(0)).cursor_pointer().text_color(rgb(if p == page { t.strong } else { t.text })).when(p == page, |d| d.bg(rgb(t.selected))).when(p != page, |d| d.group(LIT).hover(|x| x.bg(rgb(t.hover)))).child(text(name).min_w_0()))
                .on_click(cx.listener(move |m, _, _, cx| m.turn_page(p, cx)))
        });
        let narrow = self.pane_room(window) < 560.0;
        let list = div().id("setup-pages").flex_none().w(s(if narrow { 150.0 } else { 200.0 })).h_full().overflow_y_scroll().p(s(10.0)).flex().flex_col().gap(s(2.0)).border_r_1().border_color(rgb(t.pane_edge)).children(list);
        let body = match page {
            Page::Sections => self.page_sections(cx),
            Page::Look => self.page_look(cx),
            Page::Menus => self.page_menus(window, cx),
            Page::Keys => self.page_keys(cx),
            Page::Project => self.page_project(window, cx),
            Page::General => self.page_general(window, cx),
        };
        let title = PAGES.iter().find(|p| p.0 == page).unwrap().1;
        let scroll = self.setup.as_ref().unwrap().scroll.clone();
        div().flex_1().min_h_0().w_full().flex().bg(rgb(t.pane)).border_1().border_color(rgb(t.pane_edge)).rounded(s(t.r_pane)).overflow_hidden().text_size(s(t.size))
            .child(list)
            .child(div().flex_1().min_w_0().h_full().flex().flex_col()
                // It stays while the page is scrolled. Its line is that of the first part, too.
                .child(div().flex_none().pt(s(16.0)).pb(s(8.0)).border_b_1().border_color(rgb(t.pane_edge)).child(across(page, narrow, div().text_size(s(20.0)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.strong)).child(title))))
                .child(div().id("setup-page").flex_1().min_h_0().w_full().overflow_y_scroll().track_scroll(&scroll)
                    .child(across(page, narrow, body.when(!chapters(page), |d| d.mt(s(-16.0) - px(1.0))).pb(s(24.0)).flex().flex_col().gap(s(8.0))))))
    }

    fn page_sections(&self, cx: &mut Context<Self>) -> Div {
        let t = th();
        self.setup.as_ref().unwrap().places.borrow_mut().clear();
        let all = self.sections();
        let n = all.len();
        let rows: Vec<_> = all.into_iter().enumerate().map(|(i, x)| self.in_order(Order::Sections, x.key(), i, self.order_row(Order::Sections, x.key(), i, n, x.title(), self.is_shown(x), cx))).collect();
        let list = super::memory::all_columns(&self.set.list);
        let n = list.len();
        let columns: Vec<_> = list.into_iter().enumerate().map(|(i, (id, on))| {
            let fixed = id == super::memory::NAME;
            self.in_order(Order::Columns, id, i, self.order_row(Order::Columns, id, i, n, super::memory::column_name(id), on, cx).when(fixed, |d| d.tooltip(super::frame::tip("名前はいつも表示します"))))
        }).collect();
        let now = self.tile_line();
        let tile: Vec<_> = super::memory::TILE_LINES.iter().map(|&(id, name)| named(("tile-line", hash(id)), id == now, name, None).on_click(cx.listener(move |m, _, _, cx| {
            m.set.list.tile = id.into();
            m.save_set(cx);
            cx.notify();
        }))).collect();
        let common = !self.set.remember.has(Seen::Columns);
        let about = if common { "いまは列が全フォルダ共通の設定なので、ここでの変更はすべてのフォルダに効きます。" } else { "ここで決めるのは、まだ自分の列を持たないフォルダの列です。フォルダごとに変えた列は、そのまま残ります。" };
        let lists = div()
            .child(self.head_help("一覧の列", "columns-help", &[about, "ドラッグするか、選んで Alt+↑↓ で並べ替えられます。", "フォルダごとに変えるには、リストの見出しをドラッグするか、右クリックします。幅は、見出しの境目をドラッグして変えます。ダブルクリックで中身に合います。", "列がペインの幅に入りきらないときは、Shift を押しながらホイールで横に動かせます。", "「初期の列と幅に戻す」は、チェックも最初の 4 つに戻します。"], cx))
            .child(div().flex().flex_col().children(columns))
            .child(div().flex().justify_end().child(plain("columns-reset", "初期の列と幅に戻す").on_click(cx.listener(|m, _, _, cx| m.reset_list(cx)))))
            .child(self.head_help("タイルの名前の下に出す項目", "tile-help", &["解像度は、テクスチャにだけ出します。ほかのファイルは種類を出します。"], cx))
            .child(cards().children(tile))
            .child(self.head_help("モデルのサムネイル", "models-help", &[
                "FBX と OBJ のサムネイルに、マテリアルの色とテクスチャを付けます。法線や ORM は出しません。",
                "「UE マテリアル」に同じ名前のマテリアルがあれば、そこで選ばれているものを使います。なければ、ファイルに書かれているテクスチャを使います。どちらもない部分は灰色です。",
                "オフにすると、形だけを灰色で出します。切り替えると、モデルのサムネイルを作り直します。",
            ], cx))
            .child(tick("dress-models", "マテリアルを付けて表示", !self.set.gray_models).debug_selector(|| "dress-models".into()).on_click(cx.listener(|m, _, _, cx| m.dress_models(m.set.gray_models, cx))))
            .child(self.head_help("隠しファイル", "hidden-help", &[
                "Windows のプロパティで「隠しファイル」になっているものです。Git が作る .git フォルダも、ふつうはこれです。",
                "オフのあいだは中も読まないので、一覧・検索・タグの集計のどれにも出ません。",
                "オンにしても、Windows が使うファイル（$RECYCLE.BIN、desktop.ini、Thumbs.db など）は出しません。エクスプローラーと同じです。",
            ], cx))
            .child(tick("hidden", "隠しファイルとフォルダを表示", self.set.hidden).on_click(cx.listener(|m, _, _, cx| m.show_hidden(!m.set.hidden, cx))));
        let side = div()
            .child(self.head_help("サイドバーに表示する欄", "sections-help", &["ドラッグするか、選んで Alt+↑↓ で並べ替えられます。サイドバーの見出しでも、同じように入れ替えられます。"], cx))
            .child(div().flex().flex_col().children(rows))
            .child(self.head_help("フォルダツリー", "tree-help", &[
                "「並べ替え」をオンにすると、お気に入り以外のフォルダを、ドラッグか Alt+↑↓ で並べ替えられます。",
                "変わるのは、このツリーでの並び順だけです（自分用）。同じ親の中でだけ動かせて、実際のフォルダは移動しません。",
                "オフにすると名前順に戻ります。並び順は残るので、またオンにすれば元どおりです。",
                "お気に入りは、この設定に関係なくドラッグで並べ替えられます。",
                "「自動で展開」をオフにすると、フォルダを移動してもツリーの開き方は変わりません。",
            ], cx))
            .child(tick("tree-order", "フォルダツリーのドラッグ＆ドロップでの並べ替え", self.set.tree_order).on_click(cx.listener(|m, _, _, cx| {
                m.set.tree_order = !m.set.tree_order;
                m.build_tree();
                m.save_set(cx);
            })))
            .child(tick("tree-follow", "開いているフォルダまで自動で展開", !self.set.tree_still).on_click(cx.listener(|m, _, _, cx| {
                m.set.tree_still = !m.set.tree_still;
                m.reveal();
                m.build_tree();
                m.save_set(cx);
            })));
        let bars = div()
            .child(self.head_help("レイアウト", "layout-help", &["ペインのツールバーと下部バーの項目を、並べ替えたり外したりできます。"], cx))
            .child(div().flex().child(plain("arrange", "レイアウトを編集…").when(self.open.is_none(), |d| d.opacity(0.35)).on_click(cx.listener(|m, _, _, cx| {
                if m.open.is_some() {
                    m.leave_setup();
                    m.arranging = true;
                }
                cx.notify();
            }))));
        div().child(chapter("一覧", lists)).child(chapter("サイドバー", side)).child(chapter("ツールバー", bars)).text_color(rgb(t.item))
    }

    /// With their materials, or only their shape.
    fn dress_models(&mut self, on: bool, cx: &mut Context<Self>) {
        self.set.gray_models = !on;
        if let Some(o) = &self.open {
            o.engine.dress(on);
        }
        self.save_set(cx);
    }

    fn page_look(&self, cx: &mut Context<Self>) -> Div {
        let t = th();
        let look = &self.set.look;
        let tints = TINTS.iter().enumerate().map(|(i, x)| {
            let on = look.tint == x.0 || i == 0 && !TINTS.iter().any(|x| x.0 == look.tint);
            let (win, pane) = theme::swatch(x.0);
            card(x.0, on).w(s(150.0)).p(s(6.0))
                .child(div().h(s(36.0)).rounded(s(3.0)).bg(rgb(win)).p(s(6.0)).child(div().h_full().w(relative(0.6)).rounded(s(2.0)).bg(rgb(pane)).border_1().border_color(rgb(t.popup_edge))))
                .child(div().mt(s(4.0)).flex().justify_between().text_size(s(t.size_list)).text_color(rgb(if on { t.strong } else { t.item })).child(x.1).when(on, |d| d.child("✓")))
                .on_click(cx.listener(move |m, _, w, cx| m.restyle(|l| l.tint = x.0.into(), w, cx)))
        }).collect::<Vec<_>>();
        let accents = ACCENTS.iter().map(|&(c, name)| {
            let on = look.accent == c;
            way(div().id(name).size(s(34.0)).rounded(s(17.0)).border_2().border_color(if on { rgb(t.strong) } else { rgba(0) }).flex().items_center().justify_center().cursor_pointer()
                .child(div().size(s(24.0)).rounded(s(12.0)).bg(rgb(c)).flex().items_center().justify_center().text_color(rgb(0x0b0b0b)).when(on, |d| d.child("✓"))))
                .tooltip(super::frame::tip(name))
                .on_click(cx.listener(move |m, _, w, cx| m.restyle(|l| l.accent = c, w, cx)))
        }).collect::<Vec<_>>();
        let accent = ACCENTS.iter().find(|a| a.0 == look.accent).map_or(String::new(), |a| a.1.to_string());
        let title = if accent.is_empty() { format!("アクセントの色　#{:06x}", look.accent) } else { "アクセントの色".into() };
        let pick = |id: &'static str, on: bool, name: &'static str, f: fn(&mut Look), cx: &mut Context<Self>| named(id, on, name, None).on_click(cx.listener(move |m, _, w, cx| m.restyle(f, w, cx)));
        let corners = CORNERS.iter().map(|x| named(("corner", x.2 as usize), look.corners == x.0, x.1, None).on_click(cx.listener(move |m, _, w, cx| m.restyle(|l| l.corners = x.0.into(), w, cx)))).collect::<Vec<_>>();
        let density = DENSITIES.iter().map(|x| named(("density", x.3 as usize), look.density == x.0, x.1, None).on_click(cx.listener(move |m, _, w, cx| m.restyle(|l| l.density = x.0.into(), w, cx)))).collect::<Vec<_>>();
        let scales = SCALES.iter().map(|&v| named(("scale", v as usize), look.scale == v, format!("{v}%"), None).min_w(s(80.0)).on_click(cx.listener(move |m, _, w, cx| m.restyle(|l| l.scale = v, w, cx)))).collect::<Vec<_>>();
        let fonts = FONTS.iter().map(|x| {
            let (on, face) = (look.font == x.0, theme::installed(x.0));
            let d = named_in(x.0, on, face.is_some(), x.1, Some(if face.is_some() { "Loom あア亜 Aa 123" } else { "未インストール" }.into())).w(s(248.0)).flex_none();
            match face {
                Some(f) => d.font(Font { family: f.into(), ..t.font.clone() }).on_click(cx.listener(move |m, _, w, cx| m.restyle(|l| l.font = x.0.into(), w, cx))),
                None => d.cursor_default().border_color(rgba(0)).tab_stop(false),
            }
        }).collect::<Vec<_>>();
        let scenes = SCENES.iter().map(|&(id, name, c)| {
            let on = look.gradient && look.scene == id;
            card(id, on).w(s(150.0)).p(s(6.0))
                .child(div().relative().overflow_hidden().h(s(48.0)).rounded(s(3.0)).bg(rgb(c[2])).children(super::frame::glow([c[0], c[1]], 0.9)))
                .child(div().mt(s(4.0)).flex().justify_between().text_size(s(t.size_list)).text_color(rgb(if on { t.strong } else { t.item })).child(name).when(on, |d| d.child("✓")))
                .on_click(cx.listener(move |m, _, w, cx| m.restyle(|l| put_scene(l, true, id), w, cx)))
        }).collect::<Vec<_>>();
        let colors = div()
            .child(self.head_help("ウィンドウの背景", "ground-help", &["単色は、ふつうの塗りつぶしです。", "グラデーションにすると、サイドバーが背景になじみます。", "名前のついたものは、その場所をイメージした配色です。選ぶと、アクセントの色もその配色に変わります（あとから変えられます）。"], cx)).child(cards()
                .child(pick("solid", !look.gradient, "単色", |l| put_scene(l, false, ""), cx))
                .child(pick("gradient", look.gradient && theme::scene(look).is_none(), "グラデーション", |l| put_scene(l, true, ""), cx)))
            .child(cards().children(scenes))
            .child(head("色味")).child(cards().children(tints))
            .child(head(title)).child(div().flex().flex_wrap().items_center().gap(s(4.0)).children(accents).child(self.accent_button(cx)).child(div().pl(s(8.0)).quiet(t.dim).child(accent)));
        let sizes = div()
            .child(self.head_help("フォント", "font-help", &["「未インストール」のフォントは、Windows に入れてからアプリを起動し直すと選べます。"], cx)).child(cards().children(fonts))
            .child(head("拡大率")).child(cards().children(scales))
            .child(self.head_help("一覧の密度", "density-help", &["サイドバーとリストの行間です。コンパクトは詰めて多く表示し、ゆったりは広げます。"], cx)).child(cards().children(density));
        let shapes = div()
            .child(head("角の丸み")).child(cards().children(corners))
            .child(self.head_help("操作中のペイン", "mark-help", &["2 つに分けたとき、キーボードで操作している方のペインにつける印です。", "上辺の線は、ペインの上部に色の線を出します。枠は、ペイン全体を色の枠で囲みます。"], cx)).child(cards()
                .child(pick("mark-top", !look.frame, "上辺の線", |l| l.frame = false, cx))
                .child(pick("mark-frame", look.frame, "枠", |l| l.frame = true, cx)));
        div().child(chapter("色", colors)).child(chapter("文字と大きさ", sizes)).child(chapter("形", shapes))
            .child(at_end(plain("look-reset", "テーマを初期設定に戻す").on_click(cx.listener(|m, _, w, cx| m.restyle(|l| *l = Look::default(), w, cx)))).mt(s(24.0)))
    }

    pub(super) fn part_memory(&self, cx: &mut Context<Self>) -> Div {
        let t = th();
        let kinds = [(Seen::Size, "サムネイルサイズ"), (Seen::View, "表示方式（タイル／リスト）"), (Seen::Columns, "表示項目（リストの列）"), (Seen::Sort, "並び順"), (Seen::Filters, "表示するフィルタ")];
        let ticks = kinds.iter().enumerate().map(|(i, &(k, name))| tick(("memory", i), name, self.set.remember.has(k)).on_click(cx.listener(move |m, _, _, cx| m.turn_memory(k, cx)))).collect::<Vec<_>>();
        let dir = self.tabs.cur().p.folder.clone();
        let now = self.open.as_ref().map(|_| {
            // The same words on every line would say nothing.
            let none = kinds.iter().all(|x| self.set.remember.has(x.0) && self.folders.view_from(&dir, x.0).is_none());
            let first = none.then(|| div().px(s(8.0)).quiet(t.dim).child("初期状態"));
            let rows = kinds.iter().enumerate().filter(|_| !none).map(|(i, &(k, name))| {
                let from = self.folders.view_from(&dir, k);
                let (own, each) = (from == Some(dir.as_str()), self.set.remember.has(k));
                let from = match from {
                    _ if !each => "すべてのフォルダで共通".to_string(),
                    _ if own => "このフォルダの設定".into(),
                    Some(d) => format!("「{}」の設定を引き継いでいます", self.place_name(d)),
                    None => "初期状態".into(),
                };
                div().min_h(s(30.0)).px(s(8.0)).flex().items_center().gap(s(8.0)).child(div().w(s(190.0)).flex_none().child(name)).child(div().flex_1().min_w_0().quiet(t.dim).child(from))
                    .when(own && each, |d| d.child(plain(("forget", i), if dir.is_empty() { "設定を消す" } else { "親の設定に戻す" }).on_click(cx.listener(move |m, _, _, cx| m.forget_view(k, cx)))))
            });
            div().ml(s(24.0)).mt(s(4.0)).flex().flex_col().gap(s(4.0)).child(div().px(s(8.0)).pt(s(4.0)).flex().gap(s(8.0)).child(div().flex_none().quiet(t.dim).child("いま開いているフォルダ")).child(div().flex_1().min_w_0().text_color(rgb(t.strong)).child(self.place_text(&dir)))).children(first).children(rows)
        });
        div()
            .child(self.head_help("フォルダごとに記憶する項目", "memory-help", &[
                "チェックを外したものは、全フォルダ共通になります。",
                "設定していないフォルダは、いちばん近い親フォルダの設定を使います。リストの列は、リストの見出しの右クリックでも選べます。",
                "記憶は、フォルダを開いたときに使います。すでに開いているほかのペインやタブの表示は変わりません（同じフォルダを、左右で別の見せ方にできます）。",
                "いつも初期状態に戻るもの: 選択中のフィルタ、検索の語、選択中のアセット、スクロール位置",
                "フォルダに関係なく共通のもの: ペイン分割とブラウザタブ、サイドバーと詳細パネルの幅や並び、お気に入り、シェルフ、マイフィルタの定義",
                "この PC のアプリのデータ（個人用）に保存します。プロジェクトを共有しても、ほかの人の表示には影響しません。",
            ], cx))
            .children(ticks)
            .children(now)
    }

    fn page_keys(&self, cx: &mut Context<Self>) -> Div {
        let t = th();
        let x = self.setup.as_ref().unwrap();
        let key = |k: &str| div().flex_none().h(s(22.0)).px(s(8.0)).flex().items_center().rounded(s(t.r_button)).bg(rgb(t.key)).border_1().border_color(rgb(t.pill_edge)).text_size(s(t.size_list)).text_color(rgb(t.item)).child(k.to_string());
        let row = |name: &'static str| div().min_h(s(34.0)).px(s(8.0)).flex().items_center().gap(s(6.0)).child(div().flex_1().min_w_0().child(name));
        let mut out = div();
        for (i, (title, list)) in GROUPS.into_iter().enumerate() {
            out = out.child(if i == 0 {
                self.head_help(title, "keys-help", &["「変更」を押してから、使いたいキーを押してください（Esc でやめる）。", "文字だけのキーは、文字を入力しているあいだは働きません。"], cx)
            } else {
                lined(head(title))
            });
            for c in list {
                let id = c.id;
                let waits = x.record.as_ref().is_some_and(|r| r.0 == id);
                let now = self.set.keys.of(id);
                let shown = if waits { div().flex_none().text_color(rgb(t.warn)).child("キーを押してください… Esc でやめる") } else if now.is_empty() { div().flex_none().quiet(t.dim).child("なし") } else { key(now) };
                out = out.child(row(c.name).child(shown)
                    .child(way(button(("key", hash(id)), "変更")).on_click(cx.listener(move |m, _, w, cx| m.record(id, w, cx))))
                    .child(way(button(("no-key", hash(id)), "外す")).when(now.is_empty(), |d| d.opacity(0.35)).on_click(cx.listener(move |m, _, _, cx| m.set_key(id, "", cx))))
                    .child(way(icon_button(("first-key", hash(id)), "undo", format!("初期設定（{}）に戻す", if c.key.is_empty() { "なし" } else { c.key }), false).border_1().border_color(rgba(0))).when(!self.set.keys.changed(id), |d| d.opacity(0.35)).on_click(cx.listener(move |m, _, _, cx| m.first_key(id, cx)))));
                let Some((_, k, by)) = x.clash.as_ref().filter(|x| x.0 == id) else { continue };
                let box_ = div().mx(s(8.0)).p(s(8.0)).flex().flex_wrap().items_center().gap(s(8.0)).rounded(s(t.r_button)).border_1().border_color(rgb(t.warn)).bg(rgb(t.field));
                let stop = way(button("clash-stop", "やめる")).on_click(cx.listener(|m, _, _, cx| {
                    m.setup.as_mut().unwrap().clash = None;
                    cx.notify();
                }));
                let k = k.clone();
                out = out.child(match by.and_then(command) {
                    Some(o) => box_.child(div().flex_1().min_w(s(200.0)).child(format!("{k} は「{}」で使っています。", o.name)))
                        .child(way(button("clash-take", format!("こちらに割り当てる（「{}」はキーなしに）", o.name))).max_w(s(420.0)).on_click(cx.listener(move |m, _, _, cx| m.set_key(id, &k, cx)))).child(stop),
                    None => box_.child(div().flex_1().min_w(s(200.0)).child(format!("{k} は、基本の操作か Windows が使うキーなので割り当てられません。ほかのキーを選んでください。"))).child(stop),
                });
            }
        }
        out = out.child(lined(head("変更できないキー")));
        for (name, keys) in FIXED {
            out = out.child(row(name).children(keys.split(' ').map(key).collect::<Vec<_>>()));
        }
        out.child(at_end(plain("keys-reset", "すべて初期設定に戻す").on_click(cx.listener(|m, _, _, cx| {
            m.set.keys.reset();
            m.set_key("", "", cx);
        }))).mt(s(24.0))).text_color(rgb(t.item))
    }

    fn first_key(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let Some(c) = command(id) else { return };
        match self.set.keys.check(id, c.key) {
            Err(Refused::Used(by)) if !c.key.is_empty() => {
                self.setup.as_mut().unwrap().clash = Some((id, c.key.into(), Some(by)));
                cx.notify();
            }
            _ => self.set_key(id, c.key, cx),
        }
    }

    // ---- lists that are put in order ----

    /// A line with something to take hold of, a box to tick and a name.
    #[allow(clippy::too_many_arguments)]
    fn order_row(&self, list: Order, id: &'static str, i: usize, n: usize, name: &'static str, on: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = th();
        let x = self.setup.as_ref().unwrap();
        let held = x.row.as_ref().filter(|r| r.list == list && self.drag == Some(Drag::SetRow));
        let grip = div().flex_none().w(s(12.0)).flex().flex_col().gap(s(3.0)).children((0..3).map(|_| div().w_full().h(px(1.0)).bg(rgb(t.dim))));
        // Known by its name and not by its place, so that the keyboard stays with it.
        way(div().id((if list == Order::Columns { "column" } else { "section" }, hash(id))).relative().h(s(32.0)).flex_none().px(s(8.0)).flex().items_center().gap(s(8.0)).rounded(s(t.r_button)).border_1().border_color(rgba(0)).cursor_pointer())
            .group(LIT).hover(|x| x.bg(rgb(t.band)))
            .when(held.is_some_and(|r| r.id == id), |d| d.opacity(0.0))
            .child(grip).child(tick_box(on)).child(text(name).flex_1().min_w_0().when(id == super::memory::NAME, |d| d.quiet(t.dim)))
            .on_mouse_down(MouseButton::Left, cx.listener(move |m, e: &MouseDownEvent, _, _| {
                if let Some(x) = &mut m.setup {
                    x.row = Some(RowDrag { list, id, from: e.position, moved: false, own: i, to: None });
                }
            }))
            .on_click(cx.listener(move |m, e: &ClickEvent, _, cx| {
                // Not when it was dragged.
                if matches!(e, ClickEvent::Mouse(_)) && m.setup.as_ref().is_some_and(|x| x.row.as_ref().is_some_and(|r| r.moved)) {
                    return;
                }
                match (list, Section::ALL.into_iter().find(|x| x.key() == id)) {
                    (Order::Columns, _) => m.change_list(id, 0, cx),
                    (_, Some(x)) => m.toggle_section(x, cx),
                    _ => {}
                }
            }))
            .on_key_down(cx.listener(move |m, e: &KeyDownEvent, _, cx| {
                let by = match e.keystroke.key.as_str() {
                    "up" => -1,
                    "down" => 1,
                    _ => return,
                };
                if e.keystroke.modifiers.alt {
                    cx.stop_propagation();
                    if let Some(to) = i.checked_add_signed(by).filter(|to| *to < n) {
                        m.put_row(list, id, if by > 0 { to + 1 } else { to }, cx);
                    }
                }
            }))
    }

    /// Such a line in its place, or aside for the one that is dragged.
    fn in_order(&self, list: Order, id: &'static str, i: usize, row: Stateful<Div>) -> slides::Slide {
        let x = self.setup.as_ref().unwrap();
        let down = x.row.as_ref().filter(|r| r.list == list && self.drag == Some(Drag::SetRow)).and_then(|r| {
            let step = x.steps.get(&(list == Order::Columns)).copied()?;
            Some(step * slides::aside(i, r.own, r.to?))
        });
        let places = x.places.clone();
        self.slides.wrap(row_key(list, id), point(px(0.0), down.unwrap_or_default()), row).see(move |b| places.borrow_mut().push((list, b)))
    }

    /// Before the one that is at place `to` now, or last.
    pub(super) fn put_row(&mut self, list: Order, id: &str, to: usize, cx: &mut Context<Self>) {
        if list == Order::Columns {
            return self.order_list(id, to, cx);
        }
        let mut v = self.sections();
        let Some(i) = v.iter().position(|o| o.key() == id) else { return };
        if clio_catalog::shift(&mut v, i, to).is_some() {
            self.slides.turn();
            self.layout.order = v.iter().map(|x| x.key().to_string()).collect();
            self.build_side();
            cx.notify();
        }
    }

    /// The mouse moves with such a line pressed. Whether it is about that.
    pub(super) fn move_row(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let own = self.drag == Some(Drag::SetRow);
        if !own && self.drag.is_some() {
            return false;
        }
        let Some(x) = self.setup.as_mut().filter(|x| x.front) else { return false };
        let places: Vec<_> = x.row.iter().flat_map(|r| x.places.borrow().iter().filter(|p| p.0 == r.list).map(|p| p.1).collect::<Vec<_>>()).collect();
        let Some(r) = x.row.as_mut().filter(|r| own || !r.moved) else { return false };
        if !own && (at.y - r.from.y).abs() < px(5.0) {
            return true;
        }
        let to = places.iter().position(|b| at.y < b.center().y).unwrap_or(places.len());
        let here = places.iter().position(|b| b.contains(&point(b.center().x, r.from.y)));
        let to = Some(to).filter(|to| here.is_none_or(|h| *to != h && *to != h + 1));
        let (first, news, press, list, id) = (!r.moved, !r.moved || r.to != to, r.from, r.list, r.id);
        (r.moved, r.to) = (true, to);
        if let [a, b, ..] = places[..] {
            x.steps.insert(list == Order::Columns, b.top() - a.top());
        }
        if first {
            let name = if list == Order::Columns { super::memory::column_name(id) } else { Section::ALL.into_iter().find(|x| x.key() == id).map_or("", |x| x.title()) };
            self.grab(row_key(list, id), slides::Way::Down, press, at, name.into(), None);
        }
        if self.pull(at) || news {
            cx.notify();
        }
        self.drag = Some(Drag::SetRow);
        true
    }

    pub(super) fn drop_row(&mut self, cx: &mut Context<Self>) {
        if let Some((list, id, Some(to))) = self.setup.as_mut().and_then(|x| x.row.as_mut()).map(|r| (r.list, r.id, r.to.take())) {
            self.put_row(list, id, to, cx);
        }
        cx.notify();
    }

    /// Lets go of it without moving it. `forget`: the click that ends the press is over too.
    pub(super) fn free_row(&mut self, forget: bool) -> bool {
        let Some(x) = &mut self.setup else { return false };
        if forget {
            return x.row.take().is_some();
        }
        if let Some(r) = &mut x.row {
            r.to = None;
        }
        true
    }

    #[cfg(test)]
    pub(super) fn row_places(&self, list: Order) -> Vec<Bounds<Pixels>> {
        self.setup.as_ref().unwrap().places.borrow().iter().filter(|p| p.0 == list).map(|p| p.1).collect()
    }

    /// Reads everything of the user's again, from where it lies now.
    pub(super) fn reload_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let root = self.open.take().map(|o| o.project.root);
        self.homeless = clio_catalog::data_roots().err().map(|e| format!("{e:#}"));
        self.error = None;
        if self.homeless.is_some() {
            return cx.notify();
        }
        let ((set, a), (menu, b)) = (Settings::load(), crate::menu::Menu::load());
        (self.set, self.menu_set) = (set, menu);
        let (mine, c) = clio_catalog::config_dir().map_or_else(|e| (Store::default(), Some(format!("{e:#}"))), |d| Store::load(&d));
        self.mine = mine;
        self.recent = Recent::load();
        self.layout = Layout { window: self.layout.window, model: self.layout.model, ..Layout::load() };
        self.saved_layout = self.layout.clone();
        self.look_changed(window, cx);
        filter::use_exts(&self.set.kinds);
        self.name_keys(cx);
        if let Some(r) = root.or_else(|| self.recent.roots.first().cloned()) {
            self.open_project(r, window, cx);
        }
        self.boot = a.or(b).or(c);
        self.error = self.boot.clone();
        cx.notify();
    }
}

fn row_key(list: Order, id: &str) -> String {
    format!("row {} {id}", list == Order::Columns)
}

/// A number for an id made of text and more.
pub(super) fn hash(id: &str) -> usize {
    id.bytes().fold(7, |h: usize, b| h.wrapping_mul(131) ^ b as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn a_scene_brings_its_accent() {
        let mut l = Look::default();
        put_scene(&mut l, true, "ocean");
        assert_eq!((l.gradient, l.accent), (true, 0x78b0be));
        put_scene(&mut l, true, "roman");
        assert_eq!(l.accent, 0xd97b54);
        put_scene(&mut l, false, "");
        assert_eq!(l, Look::default());
        // One that was chosen since stays.
        put_scene(&mut l, true, "roman");
        l.accent = 0x123456;
        put_scene(&mut l, true, "");
        assert_eq!((l.gradient, l.accent), (true, 0x123456));
    }
}
