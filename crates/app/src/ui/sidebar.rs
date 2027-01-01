//! Left side: sections that fold, in one scrolling list.
use super::slides::Way;
use super::tabs::Middle;
use super::context::On;
use super::frame::{band, icon_button, text, tip};
use super::places::{AUTO, COLL, TO_COLL, TO_OUTSIDE, coll_of};
use super::places::Trouble;
use super::*;
use loom_catalog::outside;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Section {
    Favorites,
    Folders,
    Outside,
    Collections,
    Tags,
}

impl Section {
    pub const ALL: [Section; 5] = [Section::Favorites, Section::Folders, Section::Outside, Section::Collections, Section::Tags];

    pub fn title(self) -> &'static str {
        match self {
            Section::Favorites => "お気に入り",
            Section::Folders => "プロジェクトのフォルダ",
            Section::Outside => "外部フォルダ",
            Section::Collections => "コレクション",
            Section::Tags => "タグ",
        }
    }

    /// Name in the saved layout.
    pub fn key(self) -> &'static str {
        match self {
            Section::Favorites => "favorites",
            Section::Folders => "folders",
            Section::Outside => "outside",
            Section::Collections => "collections",
            Section::Tags => "tags",
        }
    }
}

/// Something with a name in the side bar, or on the shelf.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum SideRow {
    Head(Section),
    Hint(String),
    Favorite(String),
    Folder(String),
    /// A folder outside of the project.
    Outside(String),
    /// Number of a collection, or the name of one that is always there.
    Coll(String),
    Tag(String),
    ShelfTab(u64),
    ShelfItem(u64, String),
    /// Right of this part of the shelf.
    ShelfEdge(usize),
}

fn side_key(r: &SideRow) -> String {
    format!("side {r:?}")
}

/// The part that differs: range in `old` and number of new rows there.
fn change(old: &[SideRow], new: &[SideRow]) -> (Range<usize>, usize) {
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    (head..old.len() - tail, new.len() - tail - head)
}

fn parent(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(d, _)| d)
}

/// Whether two rows can change places.
fn kin(a: &SideRow, b: &SideRow) -> bool {
    match (a, b) {
        (SideRow::Folder(x), SideRow::Folder(y)) => x == y || !x.is_empty() && !y.is_empty() && parent(x) == parent(y),
        _ => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

impl Main {
    /// All sections in the user's order.
    pub(super) fn sections(&self) -> Vec<Section> {
        let place = |x: &Section| self.layout.order.iter().position(|k| k == x.key()).unwrap_or(usize::MAX);
        let mut v = Section::ALL.to_vec();
        v.sort_by_key(place);
        v
    }

    pub(super) fn is_shown(&self, sec: Section) -> bool {
        !self.layout.hidden.iter().any(|h| h == sec.key())
    }

    /// Makes sure that what was just put there can be seen.
    pub(super) fn show_section(&mut self, sec: Section) {
        self.layout.hidden.retain(|h| h != sec.key());
        self.layout.closed.retain(|h| h != sec.key());
        self.build_side();
    }

    pub(super) fn toggle_section(&mut self, sec: Section, cx: &mut Context<Self>) {
        if self.is_shown(sec) { self.layout.hidden.push(sec.key().into()) } else { self.layout.hidden.retain(|h| h != sec.key()) }
        self.build_side();
        cx.notify();
    }

    /// Puts a section before the one that is at place `to` among those shown.
    fn move_section(&mut self, sec: Section, to: usize, cx: &mut Context<Self>) {
        let all = self.sections();
        let mut seen: Vec<_> = all.iter().copied().filter(|x| self.is_shown(*x)).collect();
        let Some(from) = seen.iter().position(|x| *x == sec) else { return };
        if loom_catalog::shift(&mut seen, from, to).is_some() {
            self.slides.turn();
            // Hidden ones keep their places.
            let mut seen = seen.into_iter();
            self.layout.order = all.iter().map(|x| if self.is_shown(*x) { seen.next().unwrap() } else { *x }.key().to_string()).collect();
            self.build_side();
        }
        self.side_select(SideRow::Head(sec), cx);
    }

    fn fold_section(&mut self, sec: Section, cx: &mut Context<Self>) {
        let closed = &mut self.layout.closed;
        if closed.iter().any(|c| c == sec.key()) { closed.retain(|c| c != sec.key()) } else { closed.push(sec.key().into()) }
        self.build_side();
        cx.notify();
    }

    pub(super) fn build_side(&mut self) {
        let mut v = vec![];
        for sec in self.sections().into_iter().filter(|x| self.is_shown(*x)) {
            v.push(SideRow::Head(sec));
            if self.layout.closed.iter().any(|c| c == sec.key()) {
                continue;
            }
            let n = v.len();
            let tree = |out: bool| self.tree.iter().map(|r| &r.rel).filter(move |r| outside(r) == out).cloned();
            match sec {
                Section::Favorites => v.extend(self.marks.favorites().iter().map(|f| SideRow::Favorite(f.path.clone()))),
                Section::Folders => v.extend(tree(false).map(SideRow::Folder)),
                Section::Outside => v.extend(tree(true).map(SideRow::Outside)),
                Section::Collections => v.extend(AUTO.iter().map(|a| a.0.to_string()).chain(self.colls.list.iter().map(|c| c.id.to_string())).map(SideRow::Coll)),
                Section::Tags => v.extend(self.marks.all_tags().iter().cloned().map(SideRow::Tag)),
            }
            if v.len() == n {
                v.push(SideRow::Hint(match sec {
                    Section::Favorites => self.key_hint("favorite", "選んで {} で追加", "ファイルやフォルダを ＋ で追加"),
                    Section::Folders => "読み込み中…".into(),
                    Section::Outside => "＋ かドロップで登録".into(),
                    Section::Collections => String::new(),
                    Section::Tags => self.key_hint("tag", "ファイルを選んで {} で追加", "詳細パネルで追加"),
                }));
            }
        }
        // Only the changed part is replaced, which keeps the scroll position.
        let (old, new) = change(&self.side, &v);
        self.side_list.splice(old, new);
        // Rows carry an index into the tree; it is found again here once per change.
        self.tree_at = self.tree.iter().enumerate().map(|(i, r)| (r.rel.clone(), i)).collect();
        self.side = v;
    }

    pub(super) fn sidebar(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let t = th();
        let list = self.open.is_some().then(|| {
            if self.side.is_empty() {
                return div().px(s(16.0)).py(s(24.0)).flex().flex_col().items_center().quiet(t.faint).child("表示する欄がありません").child("右クリックで選べます").into_any_element();
            }
            list(self.side_list.clone(), cx.processor(|m, i, w, cx| {
                let key = side_key(&m.side[i]);
                let down = m.side_room.filter(|r| i >= r.0 && m.drag == Some(Drag::SideRow)).map_or(px(0.0), |r| s(r.1));
                let held = m.grabbed(&key);
                m.slides.wrap(key, point(px(0.0), down), div().w_full().when(held, |d| d.opacity(0.35)).child(m.side_row(i, w, cx))).into_any_element()
            })).size_full().pb(s(8.0)).into_any_element()
        });
        // The keyboard belongs to the side bar only after a click on something that is selected there: folders leave it to the files.
        div().flex_none().w(s(width)).h_full().flex().flex_col().child(div().absolute().size_0().track_focus(&self.side_focus)).py(s(4.0)).bg(t.sheer(t.side, 0.0)).rounded(s(t.r_panel)).overflow_hidden().text_size(s(t.size_list))
            .child(div().flex_1().min_h_0().children(list))
            .children(self.homeless.is_none().then(|| self.own_buttons(cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(|m, e: &MouseDownEvent, w, cx| m.open_context(On::Side, vec![], e.position, w, cx)))
    }

    /// `with` with the key in it, or `without`.
    fn key_hint(&self, id: &str, with: &str, without: &str) -> String {
        let k = self.set.keys.of(id);
        if k.is_empty() { without.into() } else { with.replace("{}", k) }
    }

    /// End of a help text of something that can be renamed.
    pub(super) fn rename_hint(&self, what: &str) -> String {
        self.key_hint("rename", &format!("　{{}} で{what}"), "")
    }

    /// To the tabs that show no files. The settings take the width of their name, and the other one what is left.
    fn own_buttons(&self, cx: &mut Context<Self>) -> Div {
        let t = th();
        let part = |id: &'static str, sign: &'static str, name: &'static str, on: bool, help: String| {
            div().id(id).debug_selector(move || id.into()).h(s(32.0)).px(s(8.0)).flex().items_center().gap(s(8.0)).rounded(s(t.r_button)).cursor_pointer().text_color(rgb(t.item))
                .when(on, |d| d.bg(rgb(t.selected))).when(!on, |d| d.group(LIT).hover(|x| x.bg(rgb(t.band))))
                .tooltip(tip(help))
                .child(icon(sign, 15.0, if on { t.dim_on } else { t.dim })).child(text(name).min_w_0())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        };
        let setup = part("open-setup", "gear", "設定", self.setup_front(), self.set.keys.hint("設定を開く", "settings")).flex_none().on_click(cx.listener(|m, _, w, cx| m.open_setup(None, w, cx)));
        let ue = self.open.is_some().then(|| part("open-ue", "sphere", "UE マテリアル", self.ue_front(), "UE マテリアル".into()).flex_1().min_w_0().on_click(cx.listener(|m, _, w, cx| m.open_materials(w, cx))));
        div().flex_none().mx(s(6.0)).flex().gap(s(2.0)).child(setup).children(ue)
    }

    /// Puts a folder before the one at place `to` among those beside it. Only the order in this tree changes, nothing on the disk.
    fn move_folder(&mut self, rel: &str, to: usize, cx: &mut Context<Self>) {
        let of = parent(rel);
        let mut v: Vec<String> = self.tree.iter().map(|r| &r.rel).filter(|r| !r.is_empty() && !outside(r) && parent(r) == of).cloned().collect();
        let Some(from) = v.iter().position(|r| r == rel) else { return };
        if loom_catalog::shift(&mut v, from, to).is_some() {
            self.slides.turn();
            let r = self.folders.edit(|f| f.set_order(&v));
            self.kept(r, cx);
            self.build_tree();
            self.note = Some("並び順を変えました（フォルダの場所はそのままです）".into());
        }
        self.side_select(SideRow::Folder(rel.into()), cx);
    }

    /// Rows of the same section.
    fn siblings(&self, of: &SideRow) -> Vec<SideRow> {
        self.side.iter().filter(|r| kin(r, of)).cloned().collect()
    }

    fn side_select(&mut self, row: SideRow, cx: &mut Context<Self>) {
        if let Some(i) = self.side.iter().position(|r| *r == row) {
            self.side_list.scroll_to_reveal_item(i);
        }
        self.side_at = Some(row);
        cx.notify();
    }

    /// The keyboard goes to where it was in the side bar, or to its top.
    pub(super) fn enter_side(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let row = self.side.iter().find(|r| self.side_at.as_ref() == Some(*r)).or(self.side.first()).cloned();
        match row {
            Some(r) => {
                window.focus(&self.side_focus, cx);
                self.side_select(r, cx);
            }
            None => self.enter_shelf(window, cx),
        }
    }

    /// Keys while something is selected in the side bar. False: not meant for it.
    pub(super) fn side_key(&mut self, e: &KeyDownEvent, cmd: Option<&'static crate::keys::Command>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (k, m) = (e.keystroke.key.as_str(), &e.keystroke.modifiers);
        let moves = m.alt && ["up", "down"].contains(&k) && match &self.side_at {
            Some(SideRow::Folder(p)) => self.set.tree_order && !p.is_empty(),
            Some(SideRow::Favorite(_) | SideRow::Head(_)) => true,
            _ => false,
        };
        if m.control && ["z", "y"].contains(&k) || cmd.is_some_and(|c| c.anywhere) && !moves {
            return false;
        }
        cx.stop_propagation();
        let plain = !m.control && !m.alt && !m.shift;
        if k == "tab" && !m.shift {
            self.enter_shelf(window, cx);
            return true;
        }
        let row = self.side_at.clone().filter(|r| self.side.contains(r));
        let (Some(row), false) = (row, k == "escape" || k == "tab") else {
            window.focus(&self.focus, cx);
            cx.notify();
            return true;
        };
        let near = self.siblings(&row);
        let at = near.iter().position(|r| *r == row).unwrap();
        let ways: Vec<_> = self.side.iter().filter(|r| !matches!(r, SideRow::Hint(_))).cloned().collect();
        let here = ways.iter().position(|r| *r == row).unwrap();
        match (k, &row) {
            ("up", SideRow::Favorite(p)) if m.alt && at > 0 => self.move_favorite(p, at - 1, cx),
            ("down", SideRow::Favorite(p)) if m.alt => self.move_favorite(p, at + 2, cx),
            ("up", SideRow::Head(x)) if m.alt && at > 0 => self.move_section(*x, at - 1, cx),
            ("down", SideRow::Head(x)) if m.alt => self.move_section(*x, at + 2, cx),
            ("up", SideRow::Folder(p)) if m.alt && at > 0 && self.set.tree_order => self.move_folder(p, at - 1, cx),
            ("down", SideRow::Folder(p)) if m.alt && self.set.tree_order => self.move_folder(p, at + 2, cx),
            ("up", _) if plain && here > 0 => self.side_select(ways[here - 1].clone(), cx),
            ("down", _) if plain && here + 1 < ways.len() => self.side_select(ways[here + 1].clone(), cx),
            ("enter" | "space", SideRow::Head(x)) => self.fold_section(*x, cx),
            ("left" | "right", SideRow::Head(x)) if self.layout.closed.iter().any(|c| c == x.key()) == (k == "right") => self.fold_section(*x, cx),
            ("left" | "right", SideRow::Folder(p) | SideRow::Outside(p)) if self.expanded.contains(p) == (k == "left") => self.fold_folder(p, cx),
            ("enter", SideRow::Favorite(p)) => self.open_favorite(p.clone(), window, cx),
            ("enter", SideRow::Folder(p) | SideRow::Outside(p)) => self.go(p.clone(), cx),
            ("enter", SideRow::Coll(c)) => self.open_place(format!("{COLL}{c}"), cx),
            ("enter" | "space", SideRow::Tag(t)) => self.toggle_tag_filter(t, cx),
            _ if cmd.is_some_and(|c| c.id == "rename") => self.start_naming(row, window, cx),
            ("delete", SideRow::Favorite(_) | SideRow::Coll(_) | SideRow::Outside(_)) if plain => {
                match &row {
                    SideRow::Favorite(p) => self.unfavorite(p, cx),
                    SideRow::Coll(c) => self.delete_coll(c, cx),
                    SideRow::Outside(p) => self.drop_root(p, cx),
                    _ => {}
                }
                if !self.side.contains(&row) {
                    match near.get(at + 1).or(at.checked_sub(1).map(|i| &near[i])) {
                        Some(n) => self.side_select(n.clone(), cx),
                        // Nothing left here: the next Delete must not hit the files unseen, so none of them stays selected.
                        None => self.side_at = None,
                    }
                }
            }
            ("menu", _) => self.side_context(&row, window, cx),
            ("f10", _) if m.shift => self.side_context(&row, window, cx),
            _ => {}
        }
        true
    }

    fn side_context(&mut self, row: &SideRow, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.side.iter().position(|r| r == row).and_then(|i| self.side_list.bounds_for_item(i)) else { return };
        let (on, what) = match row {
            SideRow::Favorite(p) => (On::Favorite, p),
            SideRow::Folder(p) | SideRow::Outside(p) => (On::Tree, p),
            SideRow::Coll(c) => (On::Coll, c),
            SideRow::Tag(t) => (On::Tag, t),
            _ => return self.open_context(On::Side, vec![], b.center(), window, cx),
        };
        self.open_context(on, vec![what.clone()], b.center(), window, cx)
    }

    fn move_favorite(&mut self, path: &str, to: usize, cx: &mut Context<Self>) {
        let r = self.marks.move_favorite(path, to);
        self.slides.turn();
        self.marked(r, cx);
        self.side_select(SideRow::Favorite(path.into()), cx);
    }

    /// While a favourite or a heading is dragged: before which one of its kind it would go.
    pub(super) fn drag_side(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(of) = self.side_at.clone() else { return };
        if matches!(of, SideRow::Folder(_)) {
            self.note = Some("このツリーでの並び順だけを変えます（フォルダは移動しません）".into());
        }
        let rows = self.side.iter().enumerate().filter(|(_, r)| kin(r, &of));
        self.side_to = rows.enumerate().find(|(_, (i, _))| self.side_list.bounds_for_item(*i).is_some_and(|b| at.y < b.center().y)).map(|(n, _)| n).or(Some(usize::MAX));
        self.side_room = self.room_in_side(&of);
        self.pull(at);
        cx.notify();
    }

    pub(super) fn grab_side(&mut self, from: Point<Pixels>, at: Point<Pixels>) {
        let Some(row) = self.side_at.clone() else { return };
        let (label, pic) = match &row {
            SideRow::Head(x) => (x.title().to_string(), None),
            SideRow::Favorite(p) => (self.marks.favorites().iter().find(|f| f.path == *p).map_or(String::new(), |f| f.label().to_string()), self.entry(p).filter(|e| e.kind == Kind::Dir && self.trouble(p).is_none()).map(|_| p.clone())),
            SideRow::Folder(p) => (self.place_name(p), Some(p.clone())),
            _ => return,
        };
        self.grab(side_key(&row), Way::Down, from, at, label, pic);
    }

    /// From which row on they make room for the dragged one, and how much. None where it would stay in its place.
    fn room_in_side(&self, of: &SideRow) -> Option<(usize, f32)> {
        let to = self.side_to?;
        let rows: Vec<usize> = (0..self.side.len()).filter(|i| kin(&self.side[*i], of)).collect();
        let own = rows.iter().position(|i| self.side[*i] == *of)?;
        let n = to.min(rows.len());
        if n == own || n == own + 1 {
            return None;
        }
        let below = |r: &SideRow| matches!((r, of), (SideRow::Folder(x), SideRow::Folder(p)) if !x.is_empty() && (parent(p).is_empty() || x.starts_with(&format!("{}/", parent(p)))));
        let row = match rows.get(n) {
            Some(i) => *i,
            None if matches!(of, SideRow::Head(_)) => self.side.len(),
            // With all that is below the last one.
            None => (rows[n - 1] + 1..self.side.len()).find(|i| !below(&self.side[*i])).unwrap_or(self.side.len()),
        };
        Some((row, if matches!(of, SideRow::Head(_)) { 36.0 } else { th().side_row }))
    }

    pub(super) fn drop_side(&mut self, cx: &mut Context<Self>) {
        self.side_room = None;
        match (self.side_to.take(), self.side_at.clone()) {
            (Some(to), Some(SideRow::Favorite(p))) => self.move_favorite(&p, to, cx),
            (Some(to), Some(SideRow::Folder(p))) => self.move_folder(&p, to, cx),
            (Some(to), Some(SideRow::Head(x))) => self.move_section(x, to, cx),
            _ => {}
        }
    }

    pub(super) fn fold_folder(&mut self, rel: &str, cx: &mut Context<Self>) {
        if !self.expanded.remove(rel) {
            self.expanded.insert(rel.into());
        }
        self.build_tree();
        cx.notify();
    }

    fn side_head(&self, sec: Section, i: usize, here: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = th();
        let open = !self.layout.closed.iter().any(|c| c == sec.key());
        let add = match sec {
            Section::Favorites => Some("選択中のもの（なければ開いているフォルダ）を追加"),
            Section::Outside => Some("外部フォルダを登録"),
            Section::Collections => Some("コレクションを作る"),
            _ => None,
        };
        let plus = add.map(|help| {
            icon_button(("add-to", i), "plus", help, false).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_click(cx.listener(move |m, e: &ClickEvent, w, cx| {
                cx.stop_propagation();
                match sec {
                    Section::Favorites => m.add_favorite(cx),
                    Section::Outside => m.pick_outside(w, cx),
                    _ => m.open_context(On::CollAdd, vec![], e.position(), w, cx),
                }
            }))
        });
        let zone = match sec {
            Section::Outside => self.zone(TO_OUTSIDE, cx),
            Section::Collections => self.zone(TO_COLL, cx),
            _ => None,
        };
        let on = here && self.side_at == Some(SideRow::Head(sec));
        // The arrow goes before the title, so the row is put together here.
        div().w_full().relative().px(s(6.0)).pb(s(2.0)).pt(s(if i == 0 { 2.0 } else { 8.0 }))
            .child(
                div().id(("head", i)).relative().rounded(s(t.r_band)).border_1().border_color(if on { rgb(t.focus) } else { rgba(0) })
                    .child(band(sec.title()).h(s(26.0)).pl(s(23.0)).pr(s(2.0)).cursor_pointer().children(plus))
                    .child(div().absolute().left(s(8.0)).top_0().h_full().flex().items_center().child(icon(if open { "down" } else { "right" }, 9.0, t.dim)))
                    .children(zone)
                    .on_mouse_down(MouseButton::Left, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                        cx.stop_propagation();
                        w.focus(&m.side_focus, cx);
                        m.side_at = Some(SideRow::Head(sec));
                        m.side_press = Some(e.position);
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |m, _, _, cx| {
                        // Not when it was dragged.
                        if m.drag.is_none() {
                            m.fold_section(sec, cx);
                        }
                    })),
            )
            .into_any_element()
    }

    /// A folder of the project, or outside of it.
    fn tree_row(&self, rel: &str, line: Stateful<Div>, out: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = th();
        let Some(r) = self.tree_at.get(rel).and_then(|i| self.tree.get(*i)) else { return div().into_any_element() };
        let (go, toggle, ask) = (rel.to_string(), rel.to_string(), rel.to_string());
        let name = self.rename_box(files::TREE, rel, cx).map_or_else(|| text(self.place_name(rel)), |b| b);
        let root = out && r.depth == 0;
        let full = root.then(|| self.place_text(rel));
        let name = if root { name.flex_none().max_w(relative(0.6)) } else { name.flex_1().min_w_0() };
        let on = *rel == self.tabs.cur().p.folder;
        let mark = (r.has_children && (r.depth > 0 || out)).then(|| icon(if r.open { "down" } else { "right" }, 9.0, if on { t.faint_on } else { t.faint }));
        line
            .pl(s(6.0 + (r.depth + usize::from(out)) as f32 * 12.0 - if out { 6.0 } else { 0.0 }))
            .gap(s(4.0))
            .child(
                div().id("mark").flex_none().w(s(18.0)).h_full().flex().items_center().justify_center().children(mark).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |m, _, _, cx| {
                        cx.stop_propagation();
                        m.fold_folder(&toggle, cx);
                    }),
                ),
            )
            .child(self.folder_sign(rel, 15.0))
            .child(name)
            // Of long paths the end is shown, where they differ most.
            .when_some(full.clone(), |d, f| d.child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis_start().text_size(s(t.size_tiny)).quiet(if on { t.faint_on } else { t.faint }).child(f)))
            .when_some(full, |d, f| d.tooltip(tip(format!("{f}　右クリックで登録を外せます"))))
            .children(self.zone(rel, cx))
            .when(self.is_cut(rel), |d| d.opacity(0.5))
            .on_mouse_down(MouseButton::Middle, self.middle(Middle::Folder(rel.into()), cx))
            .on_mouse_down(MouseButton::Left, cx.listener(move |m, e: &MouseDownEvent, _, cx| {
                m.go(go.clone(), cx);
                if m.set.tree_order && !out && !go.is_empty() {
                    (m.side_at, m.side_press) = (Some(SideRow::Folder(go.clone())), Some(e.position));
                } else if !out {
                    m.link_press = Some((e.position, go.clone()));
                }
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                m.open_context(On::Tree, vec![ask.clone()], e.position, w, cx)
            }))
            .into_any_element()
    }

    fn coll_row(&self, id: &str, row: Stateful<Div>, naming: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = th();
        let row = row.pl(s(26.0)).pr(s(10.0));
        if naming {
            return row.child(self.name_box()).into_any_element();
        }
        let (auto, on) = (self.is_auto(id), coll_of(&self.tabs.cur().p.folder) == Some(id));
        let place = format!("{COLL}{id}");
        let (go, press, ask) = (place.clone(), id.to_string(), id.to_string());
        let count = self.counts.get(id).map_or(String::new(), |n| listing::thousands(n.0 as u64));
        let lost = self.lost_in(id) > 0;
        row.children(self.zone(&place, cx)).cursor_pointer()
            .tooltip(tip(if auto { "条件に合うものが自動で集まります".to_string() } else { "ファイルをドラッグして追加できます".to_string() + &self.rename_hint("名前を変更") }))
            .child(icon(if auto { "auto" } else { "boxes" }, 14.0, if on { t.dim_on } else { t.dim }))
            .child(text(self.coll_name(id)).flex_1().min_w_0())
            .when(lost, |d| d.child(div().flex_none().text_color(rgb(t.warn)).child("⚠")))
            .child(div().flex_none().text_size(s(t.size_small)).quiet(if on { t.faint_on } else { t.faint }).child(count))
            .on_mouse_down(MouseButton::Left, cx.listener(move |m, _, w, cx| {
                cx.stop_propagation();
                w.focus(&m.side_focus, cx);
                m.side_at = Some(SideRow::Coll(press.clone()));
                m.open_place(go.clone(), cx)
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                m.open_context(On::Coll, vec![ask.clone()], e.position, w, cx)
            }))
            .into_any_element()
    }

    fn side_row(&self, i: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = th();
        let this = &self.side[i];
        let here = self.side_focus.is_focused(window);
        let ring = if here && self.side_at.as_ref() == Some(this) { rgb(t.focus) } else { rgba(0) };
        let line = |id: (&'static str, usize), on: bool| {
            div()
                .id(id)
                .w_full()
                .relative()
                .h(s(t.side_row))
                .flex()
                .items_center()
                .gap(s(6.0))
                .px(s(10.0))
                .text_color(rgb(t.item))
                .border_1()
                .border_color(ring)
                .when(on, |d| d.bg(rgb(t.selected)))
                .when(!on, |d| d.group(LIT).hover(|x| x.bg(rgb(t.band))))
        };
        let naming = self.naming.as_ref() == Some(this);
        let open = &self.tabs.cur().p.folder;
        match this {
            SideRow::Head(sec) => self.side_head(*sec, i, here, cx),
            SideRow::Hint(h) => {
                let zone = (i > 0 && self.side[i - 1] == SideRow::Head(Section::Outside)).then(|| self.zone(TO_OUTSIDE, cx)).flatten();
                div().relative().h(s(t.side_row)).pl(s(26.0)).flex().items_center().quiet(t.faint).text_size(s(t.size_small)).children(zone).child(div().min_w_0().truncate().child(h.clone())).into_any_element()
            }
            SideRow::Favorite(path) => self.favorite_row(path, line(("fav", i), here && self.side_at.as_ref() == Some(this)), i, here, cx).into_any_element(),
            SideRow::Folder(rel) => self.tree_row(rel, line(("tree", i), rel == open), false, cx),
            SideRow::Outside(rel) => self.tree_row(rel, line(("outside", i), rel == open), true, cx),
            SideRow::Coll(id) => self.coll_row(id, line(("coll", i), coll_of(open) == Some(id)), naming, cx),
            SideRow::Tag(tag) => {
                let on = self.tabs.cur().query.tags.contains(tag);
                let row = line(("tag", i), on).pl(s(26.0));
                if naming {
                    return row.pr(s(4.0)).child(self.name_box()).into_any_element();
                }
                let (name, ask) = (tag.clone(), tag.clone());
                row
                    .cursor_pointer()
                    .tooltip(tip(format!("クリックでこのタグの付いたものを検索{}", self.rename_hint("名前を変更・統合"))))
                    .child(icon("tag", 14.0, if on { t.dim_on } else { t.dim }))
                    .child(text(tag.clone()).flex_1().min_w_0())
                    .on_mouse_down(MouseButton::Left, cx.listener(move |m, _, w, cx| {
                        cx.stop_propagation();
                        w.focus(&m.side_focus, cx);
                        m.side_at = Some(SideRow::Tag(name.clone()));
                        m.toggle_tag_filter(&name, cx)
                    }))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                        cx.stop_propagation();
                        m.open_context(On::Tag, vec![ask.clone()], e.position, w, cx)
                    }))
                    .into_any_element()
            }
            SideRow::ShelfTab(_) | SideRow::ShelfItem(..) | SideRow::ShelfEdge(_) => div().into_any_element(),
        }
    }

    pub(super) fn name_box(&self) -> Div {
        let t = th();
        div().flex_1().min_w_0().h(s(20.0)).px(s(4.0)).rounded(px(2.0)).bg(rgb(t.window)).border_1().border_color(rgb(t.accent)).child(self.name_input.clone())
    }

    fn favorite_row(&self, path: &str, row: Stateful<Div>, i: usize, here: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = th();
        let row = row.pl(s(26.0)).pr(s(4.0));
        if self.naming.as_ref() == Some(&self.side[i]) {
            return row.child(self.name_box());
        }
        let on = self.side_at.as_ref() == Some(&self.side[i]);
        let row = row.border_1().border_color(if on && here { rgb(t.focus) } else { rgba(0) }).when(on && !here, |d| d.bg(rgb(t.raised)));
        let label = self.marks.favorites().iter().find(|f| f.path == path).map_or(String::new(), |f| f.label().to_string());
        let (e, away) = (self.entry(path), outside(path));
        let trouble = self.trouble(path);
        let lost = if away { trouble.is_some() } else { self.loaded && e.is_none() };
        let mark = match e.map(|e| e.kind) {
            Some(Kind::Dir) if trouble.is_some() => icon("folder-line", 14.0, t.dim).into_any_element(),
            Some(Kind::Dir) => self.folder_sign(path, 15.0),
            None if away && !self.marks.favorites().iter().any(|f| f.path == path && f.is_file()) => icon("folder", 15.0, t.dim).into_any_element(),
            _ => icon("file", 14.0, t.dim).into_any_element(),
        };
        let full = self.open.as_ref().map_or(String::new(), |o| o.project.display_path(path, self.prefs.full_paths));
        let (this, remove, ask) = (path.to_string(), path.to_string(), path.to_string());
        let zone = e.filter(|e| e.kind == Kind::Dir && !lost).and_then(|_| self.zone(path, cx));
        row.group(LIT)
            .on_mouse_down(MouseButton::Middle, self.middle(Middle::Folder(path.into()), cx))
            .children(zone)
            .on_mouse_down(MouseButton::Right, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                m.open_context(On::Favorite, vec![ask.clone()], e.position, w, cx)
            }))
            .tooltip(tip(if lost { format!("{}: {full}", trouble.map_or("見つかりません", Trouble::text)) } else { full }))
            .child(mark)
            .child(text(label).flex_1().min_w_0().when(lost, |d| d.quiet(t.faint)))
            .when(lost && trouble != Some(Trouble::Loose), |d| d.child(div().flex_none().text_color(rgb(if trouble == Some(Trouble::Away) { t.faint } else { t.warn })).child("⚠")))
            .child(
                div().id("unfav").flex_none().size(s(24.0)).flex().items_center().justify_center().invisible().group_hover(LIT, |x| x.visible())
                    .child(icon("close", 10.0, t.dim))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |m, _, _, cx| {
                        cx.stop_propagation();
                        m.unfavorite(&remove, cx);
                    })),
            )
            .on_mouse_down(MouseButton::Left, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                cx.stop_propagation();
                if e.click_count == 2 {
                    return m.open_favorite(this.clone(), w, cx);
                }
                w.focus(&m.side_focus, cx);
                m.side_at = Some(SideRow::Favorite(this.clone()));
                m.side_press = Some(e.position);
                cx.notify();
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // gpui exports a macro of the same name.
    use core::prelude::v1::test;

    #[test]
    fn only_the_difference_is_replaced() {
        let f = |v: &[&str]| v.iter().map(|x| SideRow::Tag(x.to_string())).collect::<Vec<_>>();
        assert_eq!(change(&f(&["a", "b", "c"]), &f(&["a", "x", "y", "c"])), (1..2, 2));
        assert_eq!(change(&f(&["a", "a"]), &f(&["a", "a", "a"])), (2..2, 1));
        assert_eq!(change(&f(&["a", "a", "a"]), &f(&["a"])), (1..3, 0));
        assert_eq!(change(&[], &f(&["a"])), (0..0, 1));
        assert_eq!(change(&f(&["a"]), &f(&["a"])), (1..1, 0));
    }
}
