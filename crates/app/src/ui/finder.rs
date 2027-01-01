//! The panel below the search box: where to search, and the conditions. Then the row of filters of a pane, which has nothing to do with it. Everything in it can be reached with the keyboard.
use super::context::On;
use super::help::Layer;
use super::frame::{button, choice, icon_button, text, tip};
use super::*;
use crate::filter::{KINDS, RES, SIZES, TIMES, TRIS};
use loom_catalog::Scope;

pub(super) struct Finder {
    pub open: bool,
    /// The filter whose choices are listed.
    section: Option<Which>,
    /// Place of the keyboard in `spots`.
    at: usize,
    pub focus: FocusHandle,
}

impl Finder {
    pub fn new(cx: &mut App) -> Self {
        Self { open: false, section: None, at: 0, focus: cx.focus_handle() }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Which {
    Kinds,
    Tags,
    Sizes,
    Times,
    Res,
    Tris,
}

const ALL: [Which; 6] = [Which::Kinds, Which::Tags, Which::Sizes, Which::Times, Which::Res, Which::Tris];
const SCOPES: [(Scope, &str, &str, &str); 3] = [
    (Scope::Folder, "folder-line", "このフォルダ", "search-folder"),
    (Scope::Below, "folders", "サブフォルダも", "search-below"),
    (Scope::Project, "library", "ライブラリ全体", "search-all"),
];

impl Which {
    fn label(self) -> &'static str {
        match self {
            Which::Kinds => "種類",
            Which::Tags => "タグ",
            Which::Sizes => "サイズ",
            Which::Times => "更新日時",
            Which::Res => "解像度",
            Which::Tris => "ポリゴン数",
        }
    }

    /// The choices, except for tags.
    fn names(self) -> &'static [&'static str] {
        match self {
            Which::Kinds => &KINDS,
            Which::Tags => &[],
            Which::Sizes => &SIZES,
            Which::Times => &TIMES,
            Which::Res => &RES,
            Which::Tris => &TRIS,
        }
    }

    fn mask(self, f: &mut Filter) -> Option<&mut u8> {
        Some(match self {
            Which::Kinds => &mut f.kinds,
            Which::Tags => return None,
            Which::Sizes => &mut f.sizes,
            Which::Times => &mut f.times,
            Which::Res => &mut f.res,
            Which::Tris => &mut f.tris,
        })
    }

    fn chosen(self, f: &Filter) -> Vec<String> {
        match self.mask(&mut f.clone()) {
            Some(m) => self.names().iter().enumerate().filter(|(i, _)| *m & 1 << i != 0).map(|(_, n)| n.to_string()).collect(),
            None => f.tags.iter().cloned().collect(),
        }
    }

    fn clear(self, f: &mut Filter) {
        match self.mask(f) {
            Some(m) => *m = 0,
            None => f.tags.clear(),
        }
    }
}

/// What the keyboard can reach.
#[derive(Clone, PartialEq, Debug)]
enum Spot {
    Scope(Scope),
    Filter(Which),
    Choice(Which, usize),
    Tag(String),
    Clear,
    Help,
}

/// What a search asks for besides the text.
pub(super) fn conditions(f: &Filter) -> Vec<String> {
    ALL.into_iter().map(|w| (w.label(), w.chosen(f))).filter(|x| !x.1.is_empty()).map(|(n, v)| format!("{n}: {}", v.join("・"))).collect()
}

impl Main {
    /// The three search keys, from anywhere in the window.
    pub(super) fn search_in(&mut self, scope: Scope, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.is_none() {
            return;
        }
        self.close_quick(cx);
        (self.menu, self.context) = (Menu::None, None);
        self.leave_setup();
        self.set_scope(scope, cx);
        self.search.update(cx, |s, cx| {
            window.focus(&s.focus, cx);
            s.select_all(cx);
        });
        self.show_finder(cx);
    }

    fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        if self.tabs.cur().p.scope() != scope {
            self.tabs.cur_mut().p.set_scope(scope);
            self.refilter(cx);
        }
    }

    pub(super) fn show_finder(&mut self, cx: &mut Context<Self>) {
        if !self.finder.open {
            (self.finder.open, self.finder.section, self.finder.at) = (true, None, 0);
            cx.notify();
        }
    }

    /// The search text and the filters stay.
    pub(super) fn close_finder(&mut self, cx: &mut Context<Self>) {
        self.finder.open = false;
        cx.notify();
    }

    /// Closes the panel once neither it nor the search box has the keyboard.
    pub(super) fn finder_left(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.finder.focus.is_focused(window) && !self.search.read(cx).focus.is_focused(window) {
            self.close_finder(cx);
        }
    }

    /// Counts the kinds of files if they are shown and not counted yet.
    pub(super) fn count_kinds(&mut self, i: usize) {
        let listed = self.finder.open && self.finder.section == Some(Which::Kinds) && i == self.tabs.tab().at;
        let v = self.tabs.pane(i);
        let now = (v.p.folder.clone(), v.p.scope());
        if listed && v.asked.1.as_ref() != Some(&now) {
            let kinds = filter::count_kinds(&self.seen_by(&now.0, now.1).0);
            self.tabs.tab_mut().panes[i].asked = (kinds, Some(now));
        }
        let v = self.tabs.pane(i);
        let now = (v.p.folder.clone(), v.row_scope());
        if v.filters_open && v.counted.as_ref() != Some(&now) {
            let seen = self.seen_by(&now.0, now.1).0;
            let kinds = filter::count_kinds(&seen);
            let mine = self.mine.list.iter().filter(|f| self.offers_my(&now.0, f.id)).map(|f| (f.id, filter::count_my(&seen, &self.marks, f))).collect();
            let v = &mut self.tabs.tab_mut().panes[i];
            (v.kinds, v.mine, v.counted) = (kinds, mine, Some(now));
        }
    }

    fn tags_offered(&self) -> BTreeSet<String> {
        // A chosen tag stays listed even when nothing carries it any more.
        self.marks.all_tags().union(&self.tabs.cur().query.tags).cloned().collect()
    }

    fn spots(&self) -> Vec<Spot> {
        let mut v: Vec<_> = SCOPES.iter().map(|x| Spot::Scope(x.0)).chain(ALL.map(Spot::Filter)).collect();
        match self.finder.section {
            Some(Which::Tags) => v.extend(self.tags_offered().into_iter().map(Spot::Tag)),
            Some(w) => v.extend((0..w.names().len()).map(|i| Spot::Choice(w, i))),
            None => {}
        }
        if self.tabs.cur().query.count() > 0 {
            v.push(Spot::Clear);
        }
        v.push(Spot::Help);
        v
    }

    /// From the search box into the panel, at its first or last place.
    pub(super) fn enter_finder(&mut self, last: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.show_finder(cx);
        self.finder.at = if last { self.spots().len() - 1 } else { 0 };
        window.focus(&self.finder.focus, cx);
        cx.notify();
    }

    fn back_to_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| window.focus(&s.focus, cx));
        cx.notify();
    }

    pub(super) fn finder_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let spots = self.spots();
        let at = self.finder.at.min(spots.len() - 1);
        let here = spots[at].clone();
        let find = |s: &Spot| spots.iter().position(|x| x == s);
        let to = match (e.keystroke.key.as_str(), &here) {
            ("escape", _) => {
                self.close_finder(cx);
                return window.focus(&self.focus, cx);
            }
            ("enter" | "space", _) => return self.press_spot(&here, window, cx),
            ("delete" | "backspace", Spot::Filter(w)) => {
                w.clear(&mut self.tabs.cur_mut().query);
                return self.refilter(cx);
            }
            ("tab", _) if e.keystroke.modifiers.shift => at.checked_sub(1),
            ("tab", _) => Some(at + 1).filter(|i| *i < spots.len()),
            ("left", _) => Some(at.saturating_sub(1)),
            ("right", _) => Some((at + 1).min(spots.len() - 1)),
            ("up", Spot::Scope(_)) => None,
            ("up", Spot::Filter(_)) => SCOPES.iter().position(|x| x.0 == self.tabs.cur().p.scope()),
            ("up", Spot::Choice(..) | Spot::Tag(_)) if !matches!(spots[at - 1], Spot::Choice(..) | Spot::Tag(_)) => self.finder.section.and_then(|w| find(&Spot::Filter(w))),
            ("up", _) => Some(at - 1),
            ("down", Spot::Scope(_)) => Some(SCOPES.len()),
            ("down", Spot::Filter(w)) => {
                if self.finder.section != Some(*w) {
                    self.finder.section = Some(*w);
                    self.count_kinds(self.tabs.tab().at);
                }
                Some(SCOPES.len() + ALL.len()).filter(|i| *i < self.spots().len()).or(Some(at))
            }
            ("down", _) => Some((at + 1).min(spots.len() - 1)),
            _ => return,
        };
        match to {
            Some(i) => self.finder.at = i,
            None => self.back_to_text(window, cx),
        }
        cx.notify();
    }

    fn press_spot(&mut self, s: &Spot, window: &mut Window, cx: &mut Context<Self>) {
        match s {
            Spot::Scope(x) => {
                self.set_scope(*x, cx);
                self.back_to_text(window, cx);
            }
            Spot::Filter(w) => {
                self.finder.section = (self.finder.section != Some(*w)).then_some(*w);
                self.count_kinds(self.tabs.tab().at);
            }
            Spot::Choice(w, i) => {
                if let Some(m) = w.mask(&mut self.tabs.cur_mut().query) {
                    *m ^= 1 << i;
                }
                self.refilter(cx);
            }
            Spot::Tag(t) => self.toggle_tag_filter(t, cx),
            Spot::Clear => self.clear_filters(cx),
            Spot::Help => self.toggle_help("finder-help", cx),
        }
        // Lists change their length: stay on what was pressed.
        let spots = self.spots();
        self.finder.at = spots.iter().position(|x| x == s).unwrap_or(SCOPES.len());
        cx.notify();
    }

    /// All conditions off, but not the text.
    fn clear_filters(&mut self, cx: &mut Context<Self>) {
        self.tabs.cur_mut().query.clear();
        self.refilter(cx);
    }

    pub(super) fn finder_panel(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        if !self.finder.open || !self.dialogs.is_empty() {
            return None;
        }
        let t = th();
        let hot = self.finder.focus.is_focused(window).then(|| self.spots().get(self.finder.at).cloned()).flatten();
        let ring = |s: &Spot, rest: Rgba| if hot.as_ref() == Some(s) { rgb(t.focus) } else { rest };
        let head = |x: &'static str| div().text_color(rgb(t.heading)).text_size(s(t.size_small)).font_weight(FontWeight::BOLD).child(x);
        let scope = self.tabs.cur().p.scope();
        let scopes = SCOPES.map(|(sc, pic, name, id)| {
            let key = self.set.keys.of(id).to_string();
            let on = sc == scope;
            let spot = Spot::Scope(sc);
            div().flex_1().min_w_0().flex().flex_col().items_center().gap(s(8.0))
                .child(
                    div().id(name).w_full().h(s(36.0)).flex().items_center().justify_center().gap(s(8.0)).rounded(s(4.0)).border_1().border_color(ring(&spot, rgba(0))).cursor_pointer()
                        .text_color(rgb(if on { t.strong } else { t.text }))
                        .when(on, |d| d.bg(rgb(t.picked)))
                        .when(!on, |d| d.group(LIT).hover(|x| x.bg(rgb(t.raised))))
                        .child(icon(pic, 15.0, if on { t.focus } else { t.dim })).child(text(name).min_w_0())
                        .on_click(cx.listener(move |m, _, w, cx| m.press_spot(&spot, w, cx))),
                )
                .when(!key.is_empty(), |d| d.child(div().px(s(8.0)).py(s(2.0)).rounded(s(3.0)).bg(rgb(t.key)).text_color(rgb(t.text)).text_size(s(t.size_small)).font(t.mono.clone()).child(key)))
        });
        let pills: Vec<Div> = ALL.into_iter().map(|w| {
            let on = w.chosen(&self.tabs.cur().query);
            let label = match &on[..] {
                [] => w.label().to_string(),
                [one] => format!("{}: {one}", w.label()),
                v => format!("{}: {} つ", w.label(), v.len()),
            };
            let (spot, open) = (Spot::Filter(w), self.finder.section == Some(w));
            let edge = ring(&spot, rgb(if !on.is_empty() { t.accent } else if open { t.dim } else { t.pill_edge }));
            div().flex_none().max_w_full().h(s(28.0)).flex().items_center().rounded(s(14.0)).border_1().border_color(edge).bg(rgb(if on.is_empty() { t.pill } else { t.selected })).overflow_hidden()
                .child(
                    div().id(("pill", w as usize)).h_full().min_w_0().flex().items_center().pl(s(10.0)).pr(s(if on.is_empty() { 10.0 } else { 6.0 })).cursor_pointer().group(LIT).hover(|x| x.bg(rgb(t.hover)))
                        .child(text(format!("{label} {}", if open { "▴" } else { "▾" })).min_w_0())
                        .on_click(cx.listener(move |m, _, w, cx| m.press_spot(&spot, w, cx))),
                )
                .when(!on.is_empty(), |d| d.child(
                    div().id(("unpill", w as usize)).flex_none().w(s(24.0)).h_full().flex().items_center().justify_center().cursor_pointer().group(LIT).hover(|x| x.bg(rgb(t.hover)))
                        .tooltip(tip("この条件を外す")).child(icon("close", 9.0, t.text))
                        .on_click(cx.listener(move |m, _, _, cx| {
                            w.clear(&mut m.tabs.cur_mut().query);
                            m.refilter(cx);
                        })),
                ))
        }).collect();
        // All in one line, or two halves: never one alone in the second line.
        let long: f32 = ALL.iter().map(|w| w.label().chars().count() as f32 * 12.0 + 42.0).sum();
        let room = f32::from(self.search_at.get().size.width) / t.scale - 34.0;
        let whole = ALL.iter().all(|w| w.chosen(&self.tabs.cur().query).is_empty()) && (room <= 0.0 || long <= room.max(366.0));
        let mut pills = pills.into_iter();
        let half = |v: Vec<Div>| div().flex().flex_wrap().gap(s(6.0)).children(v);
        let pills = if whole { half(pills.collect()) } else { div().flex().flex_col().gap(s(6.0)).child(half(pills.by_ref().take(3).collect())).child(half(pills.collect())) };
        let row = |spot: Spot, i: usize, name: String, on: bool, cx: &mut Context<Self>| {
            choice(("find", i), name, on).rounded(s(3.0)).border_1().border_color(ring(&spot, rgba(0))).on_click(cx.listener(move |m, _, w, cx| m.press_spot(&spot, w, cx)))
        };
        let f = &self.tabs.cur().query;
        let choices: Option<Vec<Stateful<Div>>> = self.finder.section.map(|w| match w {
            Which::Tags => self.tags_offered().into_iter().enumerate().map(|(i, tag)| row(Spot::Tag(tag.clone()), i, tag.clone(), f.tags.contains(&tag), cx)).collect(),
            _ => {
                let on = w.mask(&mut f.clone()).map_or(0, |m| *m);
                w.names().iter().enumerate().map(|(i, n)| {
                    let name = if w == Which::Kinds { format!("{n}　{}", listing::thousands(self.tabs.cur().asked.0[i] as u64)) } else { n.to_string() };
                    row(Spot::Choice(w, i), i, name, on & 1 << i != 0, cx)
                }).collect()
            }
        });
        let room = (f32::from(window.viewport_size().height) / t.scale - 390.0).clamp(84.0, 190.0);
        let choices = choices.map(|rows| {
            let none = rows.is_empty().then(|| div().px(s(8.0)).py(s(4.0)).quiet(t.dim).child("タグはまだありません。ファイルを選んで T で付けられます"));
            div().id("choices").max_h(s(room)).overflow_y_scroll().p(s(4.0)).rounded(s(6.0)).bg(rgb(t.side)).children(none).children(rows)
        });
        let clear = (f.count() > 0).then(|| {
            button("clear-filters", "条件をすべて外す").border_color(ring(&Spot::Clear, rgb(t.raised_edge))).on_click(cx.listener(|m, _, w, cx| m.press_spot(&Spot::Clear, w, cx)))
        });
        self.help.on(Layer::Finder);
        let keys: Vec<_> = SCOPES.iter().map(|x| (self.set.keys.of(x.3), x.2)).filter(|k| !k.0.is_empty()).map(|(k, n)| format!("{k}＝{n}")).collect();
        let keys = format!("どこからでも開けます: {}", keys.join("　"));
        let mut lines = vec!["入力に合わせて、すぐに絞り込みます。検索している間、ペインのフィルタは効きません。"];
        if keys.contains('＝') {
            lines.push(&keys);
        }
        lines.push("* は 0 文字以上、? は 1 文字の代わりです。使うと、拡張子も含めた名前の全体と比べます（例: *.fbx、T_*_N.png）。語の前に - を付けると、除きます。");
        lines.extend(["Esc で検索語を消し、もう一度で閉じます。", "↓ か Tab で検索場所と条件へ移り、← → で選んで Enter で決めます。条件の上で Delete を押すと、その条件を外します。"]);
        let help = self.help_in("finder-help", "検索", &lines, 320.0, true, cx).border_color(ring(&Spot::Help, rgba(0)));
        self.help.on(Layer::Page);
        let panel = div()
            .id("finder")
            .track_focus(&self.finder.focus)
            .occlude()
            .w_full()
            .min_w(s(400.0))
            .px(s(16.0))
            .pt(s(14.0))
            .pb(s(12.0))
            .flex()
            .flex_col()
            .gap(s(10.0))
            .bg(rgb(t.popup))
            .border_1()
            .border_color(rgb(t.popup_edge))
            .rounded(s(8.0))
            .shadow_lg()
            .text_size(s(t.size_list))
            .text_color(rgb(t.text))
            // Or a click in here would take the keyboard away from the text.
            .on_mouse_down(MouseButton::Left, |_, w, cx| {
                w.prevent_default();
                cx.stop_propagation();
            })
            .on_mouse_down_out(cx.listener(|m, e: &MouseDownEvent, w, cx| {
                if !m.search_at.get().contains(&e.position) && !m.help.text_contains(&e.position) {
                    m.close_finder(cx);
                    w.focus(&m.focus, cx);
                }
            }))
            .child(div().flex().items_center().h(s(24.0)).child(head("検索場所").flex_1()).child(help))
            .child(div().flex().gap(s(6.0)).p(s(4.0)).pb(s(8.0)).rounded(s(6.0)).bg(rgb(t.side)).children(scopes))
            .child(head("条件").mt(s(4.0)))
            .child(pills)
            .children(choices)
            .children(clear.map(|c| div().flex().child(c)));
        Some(div().absolute().top(s(33.0)).left_0().w_full().child(deferred(panel).with_priority(1)))
    }

    /// The row of filters below the pane's toolbar: kinds, own filters, and whether they look into sub-folders.
    pub(super) fn filter_bar(&self, i: usize, cx: &mut Context<Self>) -> Div {
        let t = th();
        let v = self.tabs.pane(i);
        let chip = |id: (&'static str, usize), name: String, on: bool| {
            div().id(id).flex_none().max_w_full().h(s(24.0)).px(s(8.0)).flex().items_center().gap(s(6.0)).rounded(s(3.0)).border_1().cursor_pointer().text_size(s(t.size_small))
                .bg(rgb(if on { t.picked } else { t.raised })).border_color(rgb(if on { t.mute } else { t.raised })).text_color(rgb(if on { t.strong } else { t.text }))
                .group(LIT).hover(|x| x.bg(rgb(t.hover)).text_color(rgb(t.strong)))
                .child(text(name).min_w_0())
        };
        // Nothing of it here: it stays in its place, only paler.
        let none_of = |d: Stateful<Div>| d.bg(rgba(0)).quiet(t.faint);
        let colors = [t.mesh, t.texture, t.hda, t.sbsar, t.other];
        let kinds: Vec<_> = KINDS.iter().enumerate().filter(|(n, _)| self.offers_kind(&v.p.folder, *n) || v.filter.kinds & 1 << n != 0).map(|(n, name)| {
            chip(("kind", n), name.to_string(), v.filter.kinds & 1 << n != 0).when(v.kinds[n] == 0 && v.filter.kinds & 1 << n == 0, none_of)
                .child(div().quiet(if v.filter.kinds & 1 << n != 0 { t.dim_on } else { t.dim }).child(listing::thousands(v.kinds[n] as u64)))
                .border_b(s(2.0)).when(v.filter.kinds & 1 << n != 0, |d| d.border_color(rgb(colors[n])))
                .on_click(cx.listener(move |m, _, _, cx| {
                    m.tabs.cur_mut().filter.kinds ^= 1 << n;
                    m.refilter(cx);
                }))
        }).collect();
        let mine: Vec<_> = self.mine.list.iter().filter(|f| self.offers_my(&v.p.folder, f.id) || v.filter.has(f.id)).map(|f| {
            let (id, on) = (f.id, v.filter.has(f.id));
            chip(("mine", id as usize), f.name.clone(), on).max_w(s(200.0)).when(!on && v.mine.get(&id).is_none_or(|n| *n == 0), none_of).tooltip(tip("右クリックで編集・複製・並べ替え・削除"))
                .child(div().flex_none().quiet(if on { t.dim_on } else { t.dim }).child(listing::thousands(v.mine.get(&id).copied().unwrap_or(0) as u64)))
                .border_b(s(2.0)).border_color(rgb(if on { f.color } else { t.raised }))
                .child(div().absolute().left_0().top_0().bottom_0().w(s(3.0)).rounded_l(s(3.0)).bg(rgb(f.color)))
                .relative()
                .on_click(cx.listener(move |m, _, _, cx| m.toggle_my(id, cx)))
                .on_mouse_down(MouseButton::Right, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    m.open_context(On::Chip, vec![id.to_string()], e.position, w, cx)
                }))
        }).collect();
        let bar = || div().flex_none().w(px(1.0)).h(s(16.0)).bg(rgb(t.raised_edge));
        let gap = (!mine.is_empty() && !kinds.is_empty()).then(bar);
        let make = div().id("make").flex_none().h(s(24.0)).px(s(8.0)).flex().items_center().rounded(s(3.0)).border_1().border_dashed().border_color(rgb(t.popup_edge)).quiet(t.dim).cursor_pointer().group(LIT).hover(|x| x.bg(rgb(t.raised)).text_color(rgb(t.dim_on)))
            .tooltip(tip("条件を組み合わせて、自分のフィルタを作る")).child("＋ 作成").on_click(cx.listener(|m, _, w, cx| m.open_form(0, false, w, cx)));
        let idle = v.searching();
        // With little height some lines have to be scrolled to, or no file would be seen.
        let rows = match self.shelf.height() {
            h if h < 420.0 => 1.0,
            h if h < 600.0 => 2.0,
            _ => 4.0,
        };
        let keep = v.narrowed().then(|| icon_button("save-rule", "auto", if self.is_rule(&v.p.folder) { "いまの絞り込みを、このオートコレクションの条件に加える" } else if idle { "いまの検索をオートコレクションとして保存" } else { "いまのフィルタをオートコレクションとして保存" }, false).on_click(cx.listener(|m, _, w, cx| m.save_rule(w, cx))));
        let coll = places::coll_of(&v.p.folder).is_some();
        let below = (!coll).then(|| {
            chip(("below", 0), "サブフォルダも".into(), v.p.below).tooltip(tip("サブフォルダの中も数えて、絞り込む"))
                .child(icon("folders", 12.0, if v.p.below { t.dim_on } else { t.dim }))
                .on_click(cx.listener(|m, _, _, cx| m.turn_below(cx)))
        });
        let none = (kinds.is_empty() && mine.is_empty()).then(|| div().quiet(t.faint).child("表示するフィルタが選ばれていません"));
        let clear = (v.filter.count() > 0).then(|| {
            div().id("unfilter").flex_none().h(s(24.0)).px(s(6.0)).flex().items_center().text_color(rgb(t.text)).underline().cursor_pointer().hover(|x| x.text_color(rgb(t.strong))).child("解除")
                .on_click(cx.listener(|m, _, _, cx| {
                    m.tabs.cur_mut().filter.clear();
                    m.refilter(cx);
                }))
        });
        div().flex_none().flex().items_center().gap(s(6.0)).px(s(8.0)).py(s(4.0)).bg(rgb(t.side)).border_b_1().border_color(rgb(t.edge)).text_size(s(t.size_small))
            .child(make)
            .child(
                div().flex_1().min_w_0().relative().flex().items_center().gap(s(6.0))
                    .child(div().id("chips").max_h(s(rows * 28.0 - 4.0)).overflow_y_scroll().flex_1().min_w_0().flex().flex_wrap().items_center().gap(s(4.0)).when(idle, |d| d.opacity(0.35)).children(below.map(|b| div().flex().items_center().gap(s(6.0)).mr(s(2.0)).child(b).child(bar()))).children(none).children(kinds).children(gap).children(mine))
                    .when(idle, |d| d.child(
                        // On top of them, so that the row keeps its height.
                        div().id("idle").absolute().size_full().occlude().flex().items_center().justify_center().tooltip(tip("検索をやめると、このフィルタに戻ります"))
                            .child(div().px(s(10.0)).py(s(2.0)).rounded(s(3.0)).bg(rgb(t.side)).text_color(rgb(t.text)).child("検索中は効きません")),
                    )),
            )
            .children(clear.filter(|_| !idle))
            .children(keep)
            .child(self.offer_button(&v.p.folder, cx))
    }

    pub(super) fn turn_below(&mut self, cx: &mut Context<Self>) {
        let p = &mut self.tabs.cur_mut().p;
        p.below = !p.below;
        self.refilter(cx);
    }
}
