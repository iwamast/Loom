//! Own filters: making and changing them, and which filters a folder offers.
use super::context::On;
use super::frame::{button, choice, icon_button, text, tip};
use super::*;
use crate::filter::{Check, KIND_IDS, KINDS};
use loom_catalog::{Cond, Look, MyFilter, MyFilters};

const LOOKS: [(Look, &str); 7] = [
    (Look::Name, "名前"),
    (Look::Kind, "種類"),
    (Look::Tag, "タグ"),
    (Look::Size, "サイズ"),
    (Look::Time, "更新日時"),
    (Look::Res, "解像度"),
    (Look::Tris, "ポリゴン数"),
];
const UE_LOOKS: [(Look, &str); 3] = [(Look::Name, "名前"), (Look::Place, "UE の場所"), (Look::Texture, "テクスチャ名")];
const COLORS: [u32; 8] = [0x5f97a8, 0xa86c66, 0xb08a5c, 0x8b7ca8, 0x6f9a63, 0xb5a04c, 0x5f7ea3, 0x8a8a8a];
const OFFERED: usize = 8;

/// The two ways to compare, what the box asks for, and what stands behind it.
fn words(l: Look, ue: bool) -> ([&'static str; 2], &'static str, &'static str) {
    match l {
        Look::Name if ue => (["を含む", "を含まない"], "文字（MI_* のような書き方も）", ""),
        Look::Name => (["を含む", "を含まない"], "文字（*.fbx のような書き方も）", ""),
        Look::Kind => (["のどれか", "以外"], "", ""),
        Look::Tag => (["が付いている", "が付いていない"], "タグ（空ならどれでも）", ""),
        Look::Size => (["以上", "以下"], "数字", "MB"),
        Look::Time => (["以内", "より前"], "数字", "日"),
        Look::Res => (["以上", "以下"], "数字（長い辺）", "px"),
        Look::Tris => (["以上", "以下"], "数字", "三角形"),
        Look::Place => (["を含む", "を含まない"], "文字（例: /Game/Env）", ""),
        Look::Texture => (["を含む", "を含まない"], "文字（例: T_Wood*）", ""),
    }
}

struct Line {
    look: Look,
    other: bool,
    /// Bits of the chosen kinds.
    kinds: u8,
    value: Entity<input::TextInput>,
}

pub(super) struct Form {
    /// 0 for a new one.
    id: u64,
    name: Entity<input::TextInput>,
    color: u32,
    any: bool,
    lines: Vec<Line>,
    /// The line whose choice of fields is open.
    list: Option<usize>,
    /// Place of the keyboard in `spots`.
    at: usize,
    pub focus: FocusHandle,
    error: Option<&'static str>,
    /// How many files it would show here, or why it cannot be used yet.
    hits: Result<usize, &'static str>,
    /// The pane it is for, or 0: the materials of Unreal.
    pane: usize,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Spot {
    Name,
    Color,
    Any,
    Look(usize),
    Kind(usize, usize),
    Value(usize),
    Other(usize),
    Remove(usize),
    Add,
    Cancel,
    Save,
}

impl Form {
    fn ue(&self) -> bool {
        self.pane == 0
    }

    /// What there can be conditions on.
    fn looks(&self) -> &'static [(Look, &'static str)] {
        if self.ue() { &UE_LOOKS } else { &LOOKS }
    }

    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.is_focused(window) || self.typing(window, cx).is_some()
    }

    fn typing(&self, window: &Window, cx: &App) -> Option<Spot> {
        let on = |i: &Entity<input::TextInput>| i.read(cx).focus.is_focused(window);
        if on(&self.name) { Some(Spot::Name) } else { self.lines.iter().position(|l| on(&l.value)).map(Spot::Value) }
    }

    fn spots(&self) -> Vec<Spot> {
        let mut v = vec![Spot::Name, Spot::Color, Spot::Any];
        for (i, l) in self.lines.iter().enumerate() {
            v.push(Spot::Look(i));
            if l.look == Look::Kind { v.extend((0..KINDS.len()).map(|k| Spot::Kind(i, k))) } else { v.push(Spot::Value(i)) }
            v.extend([Spot::Other(i), Spot::Remove(i)]);
        }
        v.extend([Spot::Add, Spot::Cancel, Spot::Save]);
        v
    }

    fn filter(&self, cx: &App) -> MyFilter {
        let conds = self.lines.iter().map(|l| {
            let kinds = KIND_IDS.iter().enumerate().filter(|(i, _)| l.kinds & 1 << i != 0).map(|x| *x.1).collect::<Vec<_>>().join(",");
            Cond { look: l.look, other: l.other, value: if l.look == Look::Kind { kinds } else { l.value.read(cx).text().trim().to_string() } }
        }).collect();
        MyFilter { id: self.id, name: self.name.read(cx).text().split_whitespace().collect::<Vec<_>>().join(" "), color: self.color, any: self.any, conds }
    }
}

/// How the per-folder setting names a filter.
fn my_id(id: u64) -> String {
    format!("my:{id}")
}

impl Main {
    // ---- making and changing ----

    pub(super) fn edit_mine<R>(&mut self, ue: bool, f: impl FnOnce(&mut MyFilters) -> Option<R>) -> anyhow::Result<Option<R>> {
        if ue { self.ue.mine.edit(|m| f(&mut m.0)) } else { self.mine.edit(f) }
    }

    fn list_mine(&self, ue: bool) -> &[MyFilter] {
        if ue { &self.ue.mine.0.list } else { &self.mine.list }
    }

    pub(super) fn open_form(&mut self, id: u64, ue: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.close_quick(cx);
        self.close_finder(cx);
        (self.menu, self.context) = (Menu::None, None);
        let old = self.list_mine(ue).iter().find(|f| f.id == id).cloned();
        let color = COLORS[self.list_mine(ue).len() % COLORS.len()];
        let f = old.unwrap_or(MyFilter { color, conds: vec![Cond { look: Look::Name, other: false, value: String::new() }], ..Default::default() });
        let name = self.form_input(if ue { "名前（例: 屋根のマテリアル）" } else { "名前（例: 石のメッシュ）" }, &f.name, cx);
        let lines = f.conds.iter().map(|c| self.line(c, ue, cx)).collect();
        window.focus(&name.read(cx).focus.clone(), cx);
        self.form = Some(Form { id: f.id, name, color: f.color, any: f.any, lines, list: None, at: 0, focus: cx.focus_handle(), error: None, hits: Ok(0), pane: if ue { 0 } else { self.tabs.cur().id } });
        if !ue {
            self.tabs.cur_mut().filters_open = true;
            self.count_kinds(self.tabs.tab().at);
        }
        self.form_changed(cx);
    }

    fn form_input(&mut self, hint: &'static str, value: &str, cx: &mut Context<Self>) -> Entity<input::TextInput> {
        let i = cx.new(input::TextInput::new);
        i.update(cx, |i, cx| {
            i.placeholder = hint.into();
            i.set_text(value, cx);
        });
        cx.subscribe(&i, |m, _, _: &input::Changed, cx| m.form_changed(cx)).detach();
        i
    }

    fn line(&mut self, c: &Cond, ue: bool, cx: &mut Context<Self>) -> Line {
        let kinds = if c.look == Look::Kind { KIND_IDS.iter().enumerate().filter(|(_, k)| c.value.split(',').any(|x| x == **k)).fold(0, |m, (i, _)| m | 1 << i) } else { 0 };
        Line { look: c.look, other: c.other, kinds, value: self.form_input(words(c.look, ue).1, if c.look == Look::Kind { "" } else { &c.value }, cx) }
    }

    #[cfg(test)]
    pub(super) fn form_conds(&self, cx: &App) -> String {
        let f = self.form.as_ref().unwrap().filter(cx);
        f.conds.iter().map(|c| format!("{}:{}", LOOKS.iter().find(|l| l.0 == c.look).unwrap().1, c.value)).collect::<Vec<_>>().join(" ")
    }

    fn form_changed(&mut self, cx: &mut Context<Self>) {
        let Some(f) = &self.form else { return };
        let my = f.filter(cx);
        let ue = f.ue();
        let hits = Check::new(&my).map(|c| if ue { self.ue.count_my(&c) } else { filter::count_my(&self.seen_by(&self.tabs.cur().p.folder, self.tabs.cur().row_scope()).0, &self.marks, &my) });
        if let Some(f) = &mut self.form {
            (f.hits, f.error) = (hits, None);
        }
        cx.notify();
    }

    pub(super) fn close_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn save_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &mut self.form else { return };
        let (my, ue) = (f.filter(cx), f.ue());
        let error = if my.name.is_empty() { Some("名前を入れてください") } else { Check::new(&my).err() };
        if error.is_some() {
            f.error = error;
            return cx.notify();
        }
        let new = my.id == 0;
        let saved = my.clone();
        let r = self.edit_mine(ue, |m| Some(m.put(saved)));
        let Some(id) = self.kept(r, cx) else { return };
        if ue {
            if new {
                self.ue.my.push(id);
            }
            self.close_form(window, cx);
            return self.sift_materials(cx);
        }
        let my = MyFilter { id, ..my };
        if new {
            // It would not be seen where the folder says which ones to show.
            if let Some((at, mut shown)) = self.shown_in(&self.tabs.cur().p.folder).map(|(d, v)| (d.to_string(), v.to_vec())) {
                shown.push(my_id(id));
                self.set_offers(&at, Some(shown), cx);
            }
            self.tabs.cur_mut().filter.my.push(my);
        } else {
            self.tabs.views().flat_map(|v| &mut v.filter.my).filter(|f| f.id == id).for_each(|f| *f = my.clone());
        }
        self.close_form(window, cx);
        self.relist();
    }

    pub(super) fn copy_filter(&mut self, id: u64, ue: bool, cx: &mut Context<Self>) {
        let r = self.edit_mine(ue, |m| {
            let i = m.list.iter().position(|f| f.id == id)?;
            let new = m.put(MyFilter { id: 0, name: format!("{} のコピー", m.list[i].name), ..m.list[i].clone() });
            let last = m.list.len() - 1;
            loom_catalog::shift(&mut m.list, last, i + 1);
            Some(new)
        });
        let Some(new) = self.kept(r, cx) else { return };
        if ue {
            return self.sift_materials(cx);
        }
        if let Some((at, mut shown)) = self.shown_in(&self.tabs.cur().p.folder).map(|(d, v)| (d.to_string(), v.to_vec())) {
            shown.push(my_id(new));
            self.set_offers(&at, Some(shown), cx);
        }
        self.relist();
    }

    pub(super) fn delete_filter(&mut self, id: u64, ue: bool, cx: &mut Context<Self>) {
        let r = self.edit_mine(ue, |m| {
            let at = m.list.iter().position(|f| f.id == id)?;
            Some((at, m.list.remove(at)))
        });
        let Some((at, f)) = self.kept(r, cx) else { return };
        if ue { self.ue.my.retain(|f| *f != id) } else { self.tabs.views().for_each(|v| v.filter.my.retain(|f| f.id != id)) }
        self.took(format!("マイフィルタ「{}」の削除", f.name), files::Back::Filter { at, filter: f, ue });
        if ue {
            return self.sift_materials(cx);
        }
        self.relist();
    }

    pub(super) fn move_filter(&mut self, id: u64, by: isize, ue: bool, cx: &mut Context<Self>) {
        let r = self.edit_mine(ue, |m| {
            let i = m.list.iter().position(|f| f.id == id)?;
            let to = i.checked_add_signed(by).filter(|t| *t < m.list.len())?;
            m.list.swap(i, to);
            Some(())
        });
        self.kept(r, cx);
        self.relist();
    }

    pub(super) fn toggle_my(&mut self, id: u64, cx: &mut Context<Self>) {
        let my = self.mine.list.iter().find(|f| f.id == id).cloned();
        let on = &mut self.tabs.cur_mut().filter.my;
        let n = on.len();
        on.retain(|f| f.id != id);
        if on.len() == n {
            on.extend(my);
        }
        self.refilter(cx);
    }

    // ---- which ones a folder offers ----

    pub(super) fn offers_kind(&self, folder: &str, kind: usize) -> bool {
        self.shown_in(folder).is_none_or(|x| x.1.iter().any(|f| f == KIND_IDS[kind]))
    }

    pub(super) fn offers_my(&self, folder: &str, id: u64) -> bool {
        self.shown_in(folder).is_none_or(|x| x.1.contains(&my_id(id)))
    }

    /// Everything that can be offered: id, name, colour, and whether it is one of the user's.
    pub(super) fn all_filters(&self) -> Vec<(String, String, u32, bool)> {
        let t = th();
        let std = KINDS.iter().zip([t.mesh, t.texture, t.hda, t.sbsar, t.kind_other]).zip(KIND_IDS).map(|((n, c), id)| (id.to_string(), n.to_string(), c, false));
        std.chain(self.mine.list.iter().map(|f| (my_id(f.id), f.name.clone(), f.color, true))).collect()
    }

    /// From here on down this folder has a setting of its own.
    pub(super) fn offer(&mut self, folder: &str, id: &str, cx: &mut Context<Self>) {
        let all: Vec<String> = self.all_filters().into_iter().map(|f| f.0).collect();
        let mut v = self.shown_in(folder).map_or_else(|| all.clone(), |x| x.1.to_vec());
        v.retain(|f| all.contains(f));
        if v.iter().any(|f| f == id) { v.retain(|f| f != id) } else { v.push(id.into()) }
        self.set_offers(folder, Some(v), cx);
    }

    pub(super) fn set_offers(&mut self, folder: &str, v: Option<Vec<String>>, cx: &mut Context<Self>) {
        // Each folder has its own, or all have the same.
        let own = self.set.remember.filters;
        let r = self.folders.edit(|f| {
            if own {
                return f.set_shown(folder, v);
            }
            f.common_filters = v;
            Some(())
        });
        self.kept(r, cx);
    }

    // ---- the keyboard ----

    pub(super) fn custom_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &mut self.form else { return };
        let typing = f.typing(window, cx);
        if typing.is_some_and(|s| if let Spot::Value(i) = s { f.lines[i].value.read(cx).composing() } else { f.name.read(cx).composing() }) {
            return;
        }
        let spots = f.spots();
        let at = typing.and_then(|t| spots.iter().position(|s| *s == t)).unwrap_or(f.at.min(spots.len() - 1));
        let by = if e.keystroke.key == "left" || e.keystroke.key == "up" { -1isize } else { 1 };
        match (e.keystroke.key.as_str(), spots[at]) {
            ("escape", _) if f.list.is_some() => f.list = None,
            ("escape", _) => self.close_form(window, cx),
            ("tab", _) => {
                let n = spots.len();
                self.form_focus(spots[if e.keystroke.modifiers.shift { at + n - 1 } else { at + 1 } % n], window, cx);
            }
            ("enter", _) if typing.is_some() => self.save_form(window, cx),
            _ if typing.is_some() => return,
            ("enter" | "space", s) => self.press_form(s, window, cx),
            ("left" | "right", Spot::Color) => {
                let i = COLORS.iter().position(|c| *c == f.color).unwrap_or(0);
                f.color = COLORS[(i as isize + by).rem_euclid(COLORS.len() as isize) as usize];
            }
            ("left" | "right", Spot::Any) => self.press_form(Spot::Any, window, cx),
            ("left" | "right" | "up" | "down", Spot::Look(i)) => {
                let looks = f.looks();
                let now = looks.iter().position(|l| l.0 == f.lines[i].look).unwrap_or(0);
                self.set_look(i, looks[(now as isize + by).rem_euclid(looks.len() as isize) as usize].0, cx);
            }
            _ => {}
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn form_focus(&mut self, s: Spot, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &mut self.form else { return };
        f.at = f.spots().iter().position(|x| *x == s).unwrap_or(0);
        let to = match s {
            Spot::Name => &f.name,
            Spot::Value(i) => &f.lines[i].value,
            _ => return window.focus(&f.focus, cx),
        };
        to.clone().update(cx, |i, cx| {
            i.select_all(cx);
            window.focus(&i.focus, cx);
        });
    }

    fn set_look(&mut self, i: usize, look: Look, cx: &mut Context<Self>) {
        let ue = self.form.as_ref().is_some_and(|f| f.pane == 0);
        let Some(l) = self.form.as_mut().and_then(|f| f.lines.get_mut(i)) else { return };
        if std::mem::replace(&mut l.look, look) != look {
            l.other = false;
            l.value.update(cx, |v, cx| {
                v.placeholder = words(look, ue).1.into();
                v.set_text("", cx);
            });
        }
        self.form_changed(cx);
    }

    fn press_form(&mut self, s: Spot, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &mut self.form else { return };
        match s {
            Spot::Color => f.color = COLORS[(COLORS.iter().position(|c| *c == f.color).unwrap_or(0) + 1) % COLORS.len()],
            Spot::Any => f.any = !f.any,
            Spot::Look(i) => f.list = (f.list != Some(i)).then_some(i),
            Spot::Kind(i, k) => f.lines[i].kinds ^= 1 << k,
            Spot::Other(i) => f.lines[i].other = !f.lines[i].other,
            Spot::Remove(i) => {
                f.lines.remove(i);
                f.list = None;
                self.form_focus(Spot::Add, window, cx);
            }
            Spot::Add => {
                let ue = self.form.as_ref().is_some_and(|f| f.pane == 0);
                let l = self.line(&Cond { look: Look::Name, other: false, value: String::new() }, ue, cx);
                let Some(f) = &mut self.form else { return };
                f.lines.push(l);
                let i = f.lines.len() - 1;
                self.form_focus(Spot::Look(i), window, cx);
            }
            Spot::Cancel => return self.close_form(window, cx),
            Spot::Save => return self.save_form(window, cx),
            Spot::Name | Spot::Value(_) => return self.form_focus(s, window, cx),
        }
        self.form_changed(cx);
    }

    // ---- drawing ----

    /// Below the row of filters of the pane that it was opened in, over the files.
    pub(super) fn form_panel(&self, pane: usize, width: f32, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let f = self.form.as_ref().filter(|f| f.pane == pane)?;
        let t = th();
        let hot = f.focus.is_focused(window).then(|| f.spots().get(f.at).copied()).flatten();
        let ring = |s: Spot, rest: u32| rgb(if hot == Some(s) { t.focus } else { rest });
        let me = cx.entity();
        let press = |s: Spot| {
            let me = me.clone();
            move |_: &ClickEvent, w: &mut Window, cx: &mut App| me.update(cx, |m, cx| m.press_form(s, w, cx))
        };
        let field = |i: &Entity<input::TextInput>, cx: &App| {
            let on = i.read(cx).focus.is_focused(window);
            div().flex_1().min_w(s(80.0)).h(s(24.0)).px(s(6.0)).rounded(s(t.r_button)).bg(rgb(t.field)).border_1().border_color(rgb(if on { t.focus } else { t.raised_edge })).child(i.clone())
        };
        let label = |x: &'static str| div().flex_none().w(s(36.0)).quiet(t.dim).child(x);
        let swatches: Vec<_> = COLORS.iter().enumerate().map(|(i, c)| {
            let c = *c;
            div().id(("swatch", i)).flex_none().size(s(24.0)).flex().items_center().justify_center().rounded(s(4.0)).border_1().border_color(if f.color == c { ring(Spot::Color, t.strong) } else { rgba(0) }).cursor_pointer()
                .child(div().size(s(16.0)).rounded(px(3.0)).bg(rgb(c)))
                .on_click(cx.listener(move |m, _, _, cx| {
                    if let Some(f) = &mut m.form {
                        f.color = c;
                    }
                    cx.notify();
                }))
        }).collect();
        let join = [("all", "すべてに一致", false), ("any", "いずれかに一致", true)].map(|(id, name, any)| {
            let on = f.any == any;
            button(id, name).when(on, |b| b.bg(rgb(t.selected)).text_color(rgb(t.strong))).border_color(if on { ring(Spot::Any, t.accent) } else { rgb(t.raised_edge) }).on_click(cx.listener(move |m, _, _, cx| {
                if let Some(f) = &mut m.form {
                    f.any = any;
                }
                m.form_changed(cx);
            }))
        });
        let mut rows = vec![];
        for (i, l) in f.lines.iter().enumerate() {
            let (ops, _, unit) = words(l.look, f.pane == 0);
            let name = f.looks().iter().find(|x| x.0 == l.look).map_or("", |x| x.1);
            let list = (f.list == Some(i)).then(|| {
                let items: Vec<_> = f.looks().iter().enumerate().map(|(n, &(look, name))| choice(("look", n), name, look == l.look).on_click(cx.listener(move |m, _, w, cx| {
                    if let Some(f) = &mut m.form {
                        f.list = None;
                    }
                    m.set_look(i, look, cx);
                    m.form_focus(if look == Look::Kind { Spot::Kind(i, 0) } else { Spot::Value(i) }, w, cx);
                }))).collect();
                let box_ = div().id("looks").occlude().w(s(130.0)).py(s(4.0)).bg(rgb(t.raised)).border_1().border_color(rgb(t.raised_edge)).rounded(s(t.r_band)).shadow_lg().children(items).on_mouse_down_out(cx.listener(|m, _, _, cx| {
                    if let Some(f) = &mut m.form {
                        f.list = None;
                    }
                    cx.notify();
                }));
                div().absolute().top(s(25.0)).left_0().child(deferred(anchored().snap_to_window_with_margin(px(6.0)).child(box_)).with_priority(2))
            });
            let look = div().relative().flex_none().child(button(("field", i), format!("{name} ▾")).w(s(98.0)).border_color(ring(Spot::Look(i), t.raised_edge)).on_click(press(Spot::Look(i)))).children(list);
            let value = if l.look == Look::Kind {
                div().flex_1().min_w_0().flex().flex_wrap().gap(s(4.0)).children((0..KINDS.len()).map(|k| {
                    let on = l.kinds & 1 << k != 0;
                    button(("form-kind", i * 8 + k), KINDS[k]).when(on, |b| b.bg(rgb(t.selected)).text_color(rgb(t.strong))).border_color(ring(Spot::Kind(i, k), if on { t.accent } else { t.raised_edge })).on_click(press(Spot::Kind(i, k)))
                }).collect::<Vec<_>>())
            } else {
                field(&l.value, cx).when(!unit.is_empty(), |d| d.flex().items_center().gap(s(4.0)).child(div().flex_none().quiet(t.faint).child(unit)))
            };
            rows.push(div().flex().items_center().gap(s(6.0)).child(look).child(value)
                .child(button(("other", i), ops[l.other as usize]).border_color(ring(Spot::Other(i), t.raised_edge)).tooltip(tip(format!("クリックで「{}」に変える", ops[!l.other as usize]))).on_click(press(Spot::Other(i))))
                .child(icon_button(("drop-line", i), "close", "この条件を消す", false).border_1().border_color(if hot == Some(Spot::Remove(i)) { rgb(t.focus) } else { rgba(0) }).on_click(press(Spot::Remove(i)))));
            if l.look == Look::Tag && l.value.read(cx).focus.is_focused(window) {
                let typed = l.value.read(cx).text().trim().to_lowercase();
                let offers: Vec<_> = self.marks.all_tags().iter().filter(|x| x.to_lowercase().contains(&typed) && x.to_lowercase() != typed).take(OFFERED).cloned().enumerate().map(|(n, tag)| {
                    button(("form-tag", n), tag.clone()).max_w(s(140.0)).on_click(cx.listener(move |m, _, _, cx| {
                        if let Some(l) = m.form.as_ref().and_then(|f| f.lines.get(i)) {
                            l.value.clone().update(cx, |v, cx| v.set_text(&tag, cx));
                        }
                    }))
                }).collect();
                if !offers.is_empty() {
                    rows.push(div().flex().flex_wrap().gap(s(4.0)).pl(s(104.0)).children(offers));
                }
            }
        }
        let say = match (f.error, &f.hits) {
            (Some(e), _) => (e.to_string(), t.warn),
            (None, Ok(n)) if f.ue() => (format!("マテリアル {} 個が一致", listing::thousands(*n as u64)), t.dim),
            (None, Ok(n)) => (format!("{}で {} 件が一致", if self.tabs.cur().p.below { "サブフォルダも含めて" } else { "この場所" }, listing::thousands(*n as u64)), t.dim),
            (None, Err(e)) => (e.to_string(), t.dim),
        };
        let room = (f32::from(window.viewport_size().height) / t.scale - 330.0 - self.shelf_h()).clamp(60.0, 240.0);
        let panel = div().id("filter-form").track_focus(&f.focus).occlude().w(s(width.max(430.0))).p(s(12.0)).flex().flex_col().gap(s(8.0)).bg(rgb(t.popup)).border_1().border_color(rgb(t.popup_edge)).rounded(s(6.0)).shadow_lg().text_size(s(t.size_list)).text_color(rgb(t.text))
            .on_mouse_down(MouseButton::Left, |_, w, cx| {
                w.prevent_default();
                cx.stop_propagation();
            })
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(div().text_color(rgb(t.heading)).text_size(s(t.size_small)).font_weight(FontWeight::BOLD).child(if f.id == 0 { "新しいフィルタ" } else { "フィルタを編集" }))
            .child(div().flex().items_center().gap(s(6.0)).child(label("名前")).child(field(&f.name, cx)).child(div().flex_none().flex().children(swatches)))
            .child(div().flex().items_center().gap(s(6.0)).child(label("条件")).children(join))
            .child(div().id("lines").max_h(s(room)).overflow_y_scroll().flex().flex_col().gap(s(6.0)).children(rows))
            .child(div().flex().items_center().gap(s(6.0))
                .child(button("add-line", "＋ 条件を追加").border_color(ring(Spot::Add, t.raised_edge)).on_click(press(Spot::Add)))
                .child(text(say.0).flex_1().min_w_0().text_size(s(t.size_small)).text_color(rgb(say.1)))
                .child(button("cancel-form", "キャンセル").border_color(ring(Spot::Cancel, t.raised_edge)).on_click(press(Spot::Cancel)))
                .child(button("save-form", "保存").bg(rgb(t.selected)).text_color(rgb(t.strong)).border_color(ring(Spot::Save, t.accent)).on_click(press(Spot::Save))));
        Some(div().absolute().top_0().left_0().child(deferred(anchored().snap_to_window_with_margin(px(6.0)).child(panel)).with_priority(1)))
    }

    /// Right end of the row of filters.
    pub(super) fn offer_button(&self, folder: &str, cx: &mut Context<Self>) -> Stateful<Div> {
        let (own, from) = match self.shown_in(folder) {
            Some((d, _)) => (d == folder, Some(d)),
            None => (false, None),
        };
        let help = match from {
            Some(_) if own => "このフォルダに表示するフィルタを選ぶ（このフォルダの設定）".to_string(),
            Some(memory::EVERYWHERE) => "表示するフィルタを選ぶ（すべてのフォルダで共通）".into(),
            Some(d) => format!("このフォルダに表示するフィルタを選ぶ（「{}」の設定を引き継ぎ中）", self.place_name(d)),
            None => "このフォルダに表示するフィルタを選ぶ".into(),
        };
        icon_button("offers", "sliders", help, own).on_click(cx.listener(|m, e: &ClickEvent, w, cx| m.open_context(On::Offers, vec![], e.position(), w, cx)))
    }
}
