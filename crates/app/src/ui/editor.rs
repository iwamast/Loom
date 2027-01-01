//! The page of the settings for the context menus, and the external tools in them. Every change is saved at once.
use super::dialog::{Dialog, done_button, tick_box};
use super::frame::{button, icon_button, text, tip};
use super::*;
use crate::menu::{self, For, Item, LINE, Part, Scene, Set, Tool};

const FIELDS: [(&str, &str); 7] = [
    ("表示名", "例: Photoshop で開く"),
    ("プログラム", r"C:\Program Files\…\app.exe"),
    ("引数", "{files}"),
    ("作業フォルダ", "空なら、開いているフォルダ"),
    ("拡張子", "png, tga（空ならすべて）"),
    ("選択数の下限", "0"),
    ("選択数の上限", "0（制限なし）"),
];

pub(super) const HELP: [&str; 7] = [
    "引数には、次のものが使えます。", "{files}　選択したものを 1 つずつ", "{file}　最初の 1 つ", "{files:|}　すべてを | でつなぐ", "{list}　一覧ファイル（UTF-8。{list16} は UTF-16）", "{folder}　開いているフォルダ", "空白を含む引数は \"…\" で囲みます。",
];

/// A tool being added or changed.
pub(super) struct ToolForm {
    pub id: String,
    fields: Vec<Entity<input::TextInput>>,
    on: For,
    pipe: bool,
    error: Option<String>,
}

/// The page of the menus in the settings.
pub(super) struct Menus {
    pub scene: Scene,
    /// What the list in the middle shows: a group by its place, or else "その他のオプション".
    group: Option<usize>,
    /// The group that gets a name.
    naming: Option<usize>,
    pub name: Entity<input::TextInput>,
    /// Before which entry the dragged one is now: the others make room there.
    over: Option<(Part, usize)>,
    /// Where the dragged one comes from.
    held: Option<(Part, usize)>,
    /// Where on the entry it was taken.
    grip: Rc<Cell<Point<Pixels>>>,
}

impl Menus {
    pub fn new(name: Entity<input::TextInput>) -> Self {
        Self { scene: Scene::File, group: None, naming: None, name, over: None, held: None, grip: Rc::default() }
    }

    /// The lists are others now: places in the old ones mean nothing.
    pub fn forget(&mut self) {
        (self.group, self.naming) = (None, None);
    }
}

/// An entry that is being dragged. From nowhere if it is not shown now.
#[derive(Clone)]
struct Held {
    from: Option<(Part, usize)>,
    id: String,
    name: SharedString,
    /// Of the entry on its way to another place.
    key: String,
}

fn slide_key(scene: Scene, id: &str, nth: usize) -> String {
    format!("menu {} {id} {nth}", scene.key())
}

const ROW: f32 = 28.0;

/// What of it is seen under the mouse.
struct Ghost(SharedString);

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = th();
        div().font(t.font.clone()).text_size(s(t.size_list)).text_color(rgb(t.item)).px(s(10.0)).h(s(26.0)).flex().items_center().rounded(s(t.r_button)).bg(rgb(t.raised)).border_1().border_color(rgb(t.accent)).shadow_lg().child(self.0.clone())
    }
}

impl Main {
    pub(super) fn menu_changed(&mut self, f: impl FnOnce(&mut menu::Menu), cx: &mut Context<Self>) {
        f(&mut self.menu_set);
        self.slides.turn();
        if let Err(e) = self.menu_set.save() {
            self.error = Some(format!("メニューの設定を保存できません: {e:#}"));
        }
        cx.notify();
    }

    /// The settings, at one of the menus.
    pub(super) fn edit_menus(&mut self, scene: Scene, window: &mut Window, cx: &mut Context<Self>) {
        self.open_setup(Some(super::setup::Page::Menus), window, cx);
        self.turn_scene(scene, cx);
    }

    fn turn_scene(&mut self, scene: Scene, cx: &mut Context<Self>) {
        if let Some(x) = &mut self.setup {
            (x.menus.scene, x.menus.group, x.menus.naming) = (scene, None, None);
        }
        cx.notify();
    }

    /// Changes the menu that is shown.
    fn scene_changed(&mut self, f: impl FnOnce(&mut Set), cx: &mut Context<Self>) {
        if let Some(scene) = self.setup.as_ref().map(|x| x.menus.scene) {
            self.menu_changed(|m| f(m.set_mut(scene)), cx);
        }
    }

    /// Before the entry at `to`, or out of the menu.
    fn move_entry(&mut self, h: &Held, to: Option<(Part, usize)>, cx: &mut Context<Self>) {
        let Some(x) = &self.setup else { return };
        let open = x.menus.group;
        let mut group = open;
        self.scene_changed(|set| match (h.from, to) {
            (Some(from), Some(to)) => {
                // The list in the middle stays with its group.
                let Some((part, at)) = set.shift(from, to) else { return };
                group = match (from, part) {
                    ((Part::Items, a), Part::Items) if Some(a) == open => Some(at),
                    ((Part::Items, a), b) => open.map(|g| g - usize::from(a < g) + usize::from(b == Part::Items && at <= g - usize::from(a < g))),
                    (_, Part::Items) => open.map(|g| g + usize::from(at <= g)),
                    _ => open,
                };
            }
            (None, Some(to)) => {
                let i = Item::One(h.id.clone());
                if set.takes(to.0, &i) && !set.has(&h.id) {
                    set.put(to.0, to.1, i);
                    group = open.map(|g| g + usize::from(to.0 == Part::Items && to.1 <= g));
                }
            }
            (Some((part, i)), None) => {
                set.take(part, i);
                if part == Part::Items {
                    group = open.filter(|g| *g != i).map(|g| g - usize::from(i < g));
                }
            }
            _ => {}
        }, cx);
        if let Some(x) = &mut self.setup {
            (x.menus.group, x.menus.naming) = (group, None);
        }
    }

    fn can_go(&self, h: &Held, to: Part) -> bool {
        let Some(x) = &self.setup else { return false };
        let set = self.menu_set.set(x.menus.scene);
        match h.from {
            Some((Part::Items, i)) => set.items.get(i).is_some_and(|i| set.takes(to, i)),
            _ => set.takes(to, &Item::One(h.id.clone())),
        }
    }

    /// While an entry is dragged over the list `part`, which is at `area`..
    fn drag_entry(&mut self, h: &Held, part: Part, keys: &[String], area: Bounds<Pixels>, at: Point<Pixels>, cx: &mut Context<Self>) {
        let over = (area.contains(&at) && self.can_go(h, part)).then(|| (part, keys.iter().position(|k| self.slides.place(k).is_some_and(|b| at.y < b.center().y)).unwrap_or(keys.len())));
        let Some(x) = &mut self.setup else { return };
        if x.menus.over != over && (over.is_some() || x.menus.over.is_some_and(|o| o.0 == part)) {
            (x.menus.over, x.menus.held) = (over, h.from);
            cx.notify();
        }
    }

    fn drop_entry(&mut self, h: &Held, to: Option<(Part, usize)>, window: &Window, cx: &mut Context<Self>) {
        if let Some(x) = &mut self.setup {
            x.menus.over = None;
            self.slides.throw(&h.key, window.mouse_position() - x.menus.grip.get());
        }
        self.move_entry(h, to, cx);
        cx.notify();
    }

    fn name_group(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(x) = &mut self.setup else { return };
        let Some(Item::Group { group, .. }) = self.menu_set.set(x.menus.scene).items.get(i) else { return };
        (x.menus.naming, x.menus.group) = (Some(i), Some(i));
        x.menus.name.update(cx, |f, cx| {
            f.set_text(group, cx);
            f.select_all(cx);
            window.focus(&f.focus, cx);
        });
        cx.notify();
    }

    pub(super) fn finish_group(&mut self, keep: bool, cx: &mut Context<Self>) {
        let Some(x) = &mut self.setup else { return };
        let (Some(i), name) = (x.menus.naming.take(), x.menus.name.read(cx).text().trim().to_string()) else { return cx.notify() };
        if keep && !name.is_empty() {
            self.scene_changed(|s| if let Some(Item::Group { group, .. }) = s.items.get_mut(i) { *group = name }, cx);
        }
        cx.notify();
    }

    fn entry_name(&self, i: &Item) -> String {
        match i {
            Item::One(i) if i == LINE => "区切り線".into(),
            Item::One(i) => self.menu_set.label(i),
            Item::Group { group, .. } => group.clone(),
        }
    }

    pub(super) fn page_menus(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let x = &self.setup.as_ref().unwrap().menus;
        let scene = x.scene;
        let set = self.menu_set.set(scene);
        let tabs = Scene::ALL.map(|c| super::setup::plain(("scene", c as usize), c.title()).when(c == scene, |b| b.bg(rgb(t.selected)).border_color(rgb(t.accent)).text_color(rgb(t.strong))).on_click(cx.listener(move |m, _, _, cx| m.turn_scene(c, cx))));
        let icons = scene.has_icons().then(|| {
            let all: Vec<_> = set.icons.iter().enumerate().map(|(i, id)| {
                let row = self.entry_row(Part::Icons, i, &Item::One(id.clone()), 1, window, cx).flex_none().w(s(168.0));
                self.slides.wrap(slide_key(scene, id, 1), Point::default(), row)
            }).collect();
            div().flex().flex_wrap().items_center().gap(s(4.0)).p(s(4.0)).min_h(s(40.0)).rounded(s(t.r_button)).bg(rgb(t.field)).children(all).child(self.end_of(Part::Icons, cx).h(s(30.0)).min_w(s(40.0)))
        });
        // Lines have no name: known by how many come before.
        let list = |part: Part, v: Vec<Item>, cx: &mut Context<Self>| {
            let mut seen: HashMap<String, usize> = HashMap::new();
            let dragged = if let (Some((p, to)), true) = (x.over, cx.has_active_drag()) { (p == part).then_some(to) } else { None };
            let own = dragged.and(x.held).filter(|h| h.0 == part).map(|h| h.1);
            let mut keys = vec![];
            let rows = v.iter().enumerate().map(|(i, e)| {
                let n = seen.entry(self.entry_name(e)).or_default();
                *n += 1;
                let row = self.entry_row(part, i, e, *n, window, cx);
                let key = row_key(scene, part, e, *n);
                keys.push(key.clone());
                let by = dragged.map_or(0.0, |to| own.map_or(if i >= to { 1.0 } else { 0.0 }, |own| slides::aside(i, own, to)));
                self.slides.wrap(key, point(px(0.0), s(by * ROW)), row.when(own == Some(i), |d| d.opacity(0.0)))
            }).collect::<Vec<_>>();
            div().children(rows)
                .on_drag_move(cx.listener(move |m, e: &DragMoveEvent<Held>, _, cx| {
                    let h = e.drag(cx).clone();
                    m.drag_entry(&h, part, &keys, e.bounds, e.event.position, cx)
                }))
                .on_drop(cx.listener(move |m, h: &Held, w, cx| {
                    let to = m.setup.as_ref().and_then(|x| x.menus.over).filter(|o| o.0 == part);
                    if to.is_some() { m.drop_entry(h, to, w, cx) }
                }))
        };
        let one = |v: &[String]| v.iter().cloned().map(Item::One).collect::<Vec<_>>();
        let first = list(Part::Items, set.items.clone(), cx);
        let (part, title, inner) = match x.group.and_then(|g| Some((g, set.items.get(g)?))) {
            Some((g, Item::Group { group, items })) => (Part::Group(g), format!("グループ「{group}」の中"), one(items)),
            _ => (Part::More, "「その他のオプション」の中".into(), one(&set.more)),
        };
        let middle = list(part, inner, cx);
        let note = (part == Part::More).then(|| div().px(s(8.0)).py(s(6.0)).text_size(s(t.size_small)).quiet(t.dim).child("この下に Windows の項目が並びます。メニューを開いて「固定」を押すと、左の列に入ります。"));
        let hidden: Vec<_> = self.menu_set.hidden(scene).into_iter().map(|id| {
            let own = slide_key(scene, &id, 1);
            let held = Held { from: None, name: self.menu_set.label(&id).into(), id: id.clone(), key: own.clone() };
            let (key, click) = (id.clone(), id.clone());
            let row = self.line_of(&held, super::setup::hash(&id))
                .child(super::setup::way(icon_button(("show", super::setup::hash(&id)), "plus", "メニューに出す", false).size(s(22.0)).border_1().border_color(rgba(0))).tab_stop(false).on_click(cx.listener(move |m, _, _, cx| m.show_entry(&click, cx))))
                .on_key_down(cx.listener(move |m, e: &KeyDownEvent, _, cx| {
                    if ["enter", "space"].contains(&e.keystroke.key.as_str()) {
                        cx.stop_propagation();
                        m.show_entry(&key, cx);
                    }
                }));
            self.slides.wrap(own, Point::default(), row)
        }).collect();
        let column = |title: String, body: Div| div().flex_1().min_w(s(190.0)).flex().flex_col().gap(s(4.0)).child(div().flex_none().text_size(s(t.size_small)).text_color(rgb(t.heading)).truncate().child(title)).child(body.flex_1().flex().flex_col().p(s(4.0)).min_h(s(160.0)).rounded(s(t.r_button)).bg(rgb(t.field)));
        let out = div().id("menu-out").flex_1().min_h(s(26.0)).rounded(s(t.r_button)).drag_over::<Held>(|d, h, _, _| if h.from.is_some() { d.bg(rgb(th().selected)) } else { d }).on_drop(cx.listener(|m, h: &Held, w, cx| m.drop_entry(h, None, w, cx)));
        let add = |i: Item, cx: &mut Context<Self>, m: &mut Self| m.scene_changed(|s| s.put(Part::Items, usize::MAX, i), cx);
        div()
            .child(self.head_help("場面", "menus-help", &[
                "右クリックした場所ごとに、並びと隠した項目を別々に覚えます。いくつかに当てはまるときは、サイドバー・空白・複数選択・外部フォルダ・検索結果・フォルダとファイルの順で決まります。",
                "ドラッグで、列の間も動かせます。キーボードは Tab で選んで、Alt+↑↓（アイコンは Alt+←→）で並べ替え、Alt+→ で真ん中の列へ、Alt+← で左の列へ、Delete で隠します。",
                "使えない場面の項目（1 ペインのときの「もう一方のペインに…」など）は、並べてあっても自動で出ません。",
                "隠した項目も、ショートカットでは使えます。",
                "変更はすぐに保存され、すべてのプロジェクトで共通です。",
            ], cx))
            .child(div().flex().flex_wrap().items_center().gap(s(6.0)).children(tabs))
            .children(icons.map(|i| div().flex().flex_col().gap(s(8.0)).child(super::setup::lined(super::setup::head("上のアイコン"))).child(i)))
            .child(super::setup::lined(super::setup::head("メニューの中身")))
            .child(div().flex().flex_wrap().gap(s(6.0))
                .child(super::setup::plain("add-group", "＋ グループ").on_click(cx.listener(move |m, _, w, cx| {
                    add(Item::Group { group: "グループ".into(), items: vec![] }, cx, m);
                    let n = m.menu_set.set(scene).items.len();
                    m.name_group(n - 1, w, cx);
                })))
                .child(super::setup::plain("add-line", "＋ 区切り線").on_click(cx.listener(move |m, _, _, cx| add(Item::One(LINE.into()), cx, m))))
                .child(super::setup::plain("new-tool", "＋ 外部ツール…").on_click(cx.listener(|m, _, w, cx| m.open_tool(Tool { args: "{files}".into(), min: 1, ..Default::default() }, w, cx)))))
            .child(div().flex().flex_wrap().items_stretch().gap(s(10.0))
                .child(column("メニュー".into(), first))
                .child(column(title, middle.children(note)))
                .child(column("表示しない項目".into(), div().children(hidden).child(out))))
            .child(super::setup::at_end(super::setup::plain("menu-reset", format!("「{}」を初期の並びに戻す", scene.title())).tooltip(tip("登録した外部ツールは消えません")).on_click(cx.listener(move |m, _, _, cx| {
                m.turn_scene(scene, cx);
                m.menu_changed(|s| s.reset(scene), cx);
            }))).mt(s(8.0)))
            .text_color(rgb(t.item))
    }

    fn show_entry(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(scene) = self.setup.as_ref().map(|x| x.menus.scene) {
            self.menu_changed(|m| m.show(scene, id), cx);
        }
    }

    /// The rest of a list, to drop something at its end.
    fn end_of(&self, part: Part, cx: &mut Context<Self>) -> Stateful<Div> {
        div().id(("menu-end", part_key(part))).flex_1().min_h(s(26.0)).rounded(s(th().r_button)).drag_over::<Held>(|d, _, _, _| d.bg(rgb(th().selected))).on_drop(cx.listener(move |m, h: &Held, w, cx| m.drop_entry(h, Some((part, usize::MAX)), w, cx)))
    }

    /// An entry that can be dragged, without its buttons.
    fn line_of(&self, h: &Held, key: usize) -> Stateful<Div> {
        let t = th();
        let grip = self.setup.as_ref().map_or_else(Rc::default, |x| x.menus.grip.clone());
        let lost = self.menu_set.tool(&h.id).is_some_and(|t| !t.path().is_file());
        let sign = div().flex_none().w(s(10.0)).flex().flex_col().gap(s(3.0)).children((0..3).map(|_| div().w_full().h(px(1.0)).bg(rgb(t.dim))));
        let name = if h.id == LINE { div().flex_1().h(px(1.0)).bg(rgb(t.dim)) } else { text(h.name.clone()).flex_1().min_w_0() };
        super::setup::way(div().id(("entry", key)).h(s(ROW)).flex_none().pl(s(6.0)).pr(s(2.0)).flex().items_center().gap(s(6.0)).rounded(s(t.r_button)).border_1().border_color(rgba(0)).cursor_pointer().text_size(s(t.size_list)))
            .group(LIT).hover(|x| x.bg(rgb(t.band)))
            .child(sign).children(menu::icon_of(&h.id).map(|i| icon(i, 13.0, t.dim))).child(name)
            .when(lost, |d| d.child(div().flex_none().text_color(rgb(t.warn)).child("⚠")).tooltip(tip("プログラムが見つかりません")))
            .on_drag(h.clone(), move |h, at, _, cx| {
                grip.set(at);
                cx.new(|_| Ghost(h.name.clone()))
            })
    }

    fn entry_row(&self, part: Part, i: usize, e: &Item, nth: usize, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = th();
        let x = &self.setup.as_ref().unwrap().menus;
        let name = self.entry_name(e);
        let group = matches!(e, Item::Group { .. });
        if group && x.naming == Some(i) && part == Part::Items {
            return div().id("group-name").h(s(28.0)).child(super::setup::field(&x.name, window, cx));
        }
        let id = match e {
            Item::One(i) => i.clone(),
            Item::Group { .. } => format!("group {name} {nth}"),
        };
        let held = Held { from: Some((part, i)), id: id.clone(), name: name.into(), key: row_key(x.scene, part, e, nth) };
        // Its place may change while the keyboard is at it.
        let row = self.line_of(&held, if id == LINE { part_key(part) * 1000 + nth } else { super::setup::hash(&id) });
        let more = id == "more";
        let on = part == Part::Items && if group { x.group == Some(i) } else { more && x.group.is_none() };
        let tool = self.menu_set.tool(&id).cloned();
        let (key, out) = (held.clone(), held);
        let len = self.menu_set.set(x.scene).len(part);
        let middle = x.group.map_or(Part::More, Part::Group);
        // Names that there may be no room for can be read under the mouse.
        let wide: f32 = key.name.chars().map(|c| if c.is_ascii() { 0.6 } else { 1.0 }).sum();
        let long = wide > if part == Part::Icons { 7.0 } else { 12.0 } && !tool.as_ref().is_some_and(|t| !t.path().is_file());
        let full = key.name.clone();
        row.when(on, |d| d.bg(rgb(t.selected)))
            .when(long, |d| d.tooltip(tip(full)))
            .when(group || more, |d| d.child(icon("right", 9.0, t.dim)).on_click(cx.listener(move |m, e: &ClickEvent, w, cx| {
                if let Some(x) = &mut m.setup {
                    x.menus.group = group.then_some(i);
                }
                if group && e.click_count() == 2 {
                    m.name_group(i, w, cx);
                }
                cx.notify();
            })))
            .when_some(tool, |d, t| d.child(button(("tool", i), "設定").h(s(20.0)).on_click(cx.listener(move |m, _, w, cx| {
                cx.stop_propagation();
                m.open_tool(t.clone(), w, cx)
            }))))
            .child(div().id(("hide", super::setup::hash(&format!("{id} {nth}")))).flex_none().size(s(22.0)).flex().items_center().justify_center().rounded(s(t.r_button)).hover(|x| x.bg(rgb(t.hover))).tooltip(tip(if group || id == LINE { "消す（Delete）" } else { "隠す（Delete）" })).child(icon("close", 9.0, t.dim))
                .on_click(cx.listener(move |m, _, _, cx| {
                    cx.stop_propagation();
                    m.move_entry(&out, None, cx);
                })))
            // The lists look for the place themselves.
            .when(part == Part::Icons, |d| d.drag_over::<Held>(|d, _, _, _| d.border_0().border_l_2().border_color(rgb(th().accent)))
                .on_drop(cx.listener(move |m, h: &Held, w, cx| m.drop_entry(h, Some((part, i)), w, cx))))
            .on_key_down(cx.listener(move |m, e: &KeyDownEvent, w, cx| {
                let k = e.keystroke.key.as_str();
                let alt = e.keystroke.modifiers.alt;
                let (back, on) = if part == Part::Icons { ("left", "right") } else { ("up", "down") };
                let to = match k {
                    "delete" => None,
                    "f2" if group => return m.name_group(i, w, cx),
                    _ if alt && k == back && i > 0 => Some((part, i - 1)),
                    _ if alt && k == on && i + 1 < len => Some((part, i + 2)),
                    "right" if alt && part == Part::Items => Some((middle, usize::MAX)),
                    "left" if alt && matches!(part, Part::More | Part::Group(_)) => Some((Part::Items, usize::MAX)),
                    _ => return,
                };
                cx.stop_propagation();
                m.move_entry(&key, to, cx);
            }))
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
        // From a menu that is always the same it goes to the one of files.
        let scene = self.setup.as_ref().map_or(Scene::File, |x| x.menus.scene);
        self.menu_changed(|m| m.put_tool(t, scene), cx);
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
        let line = |label: &'static str| div().flex().items_center().gap(s(10.0)).child(div().w(s(100.0)).flex_none().quiet(t.dim).child(label));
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

/// Lines have no name of their own: known by how many come before.
fn row_key(scene: Scene, part: Part, i: &Item, nth: usize) -> String {
    match i {
        Item::One(i) if i == LINE => slide_key(scene, &format!("line {}", part_key(part)), nth),
        Item::One(i) => slide_key(scene, i, 1),
        Item::Group { group, .. } => slide_key(scene, &format!("group {group}"), nth),
    }
}

fn part_key(p: Part) -> usize {
    match p {
        Part::Icons => 0,
        Part::Items => 1,
        Part::More => 2,
        Part::Group(g) => 3 + g,
    }
}
