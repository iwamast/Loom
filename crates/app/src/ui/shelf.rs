//! The shelf below the title bar: tabs with short cuts to folders and files of the project.
use super::context::On;
use super::dialog::{Dialog, Link};
use super::drop::Carry;
use super::files::Back;
use super::frame::{Drag, icon_button, text, tip};
use super::places::TO_SHELF;
use super::sidebar::SideRow;
use super::*;
use clio_catalog::{BAR, Place, ROOT, ShelfItem, is_bar, is_program, outside, shift};

const STRIP: f32 = 27.0;
const BODY: f32 = 54.0;
const MARGIN: f32 = 4.0;

pub(super) struct Shelf {
    /// `ShelfTab` or `ShelfItem`: what the keyboard is at.
    pub at: Option<SideRow>,
    pub focus: FocusHandle,
    pub press: Option<(Point<Pixels>, u64, String)>,
    scroll: ScrollHandle,
    tab_scroll: ScrollHandle,
    /// The dragged tab changed places and has not been drawn there yet.
    moved: bool,
    body: Rc<Cell<Bounds<Pixels>>>,
    /// Programs outside of the project: whether they are there, and a number that changes with the file.
    there: HashMap<String, Option<u64>>,
    looked: Option<std::time::Instant>,
    looking: bool,
}

/// Programs are looked for again after this long, while the shelf is on screen.
const LOOK_AGAIN: Duration = Duration::from_secs(5);

/// The path that everything else knows the thing by: the project's own folder has none.
pub(super) fn real(path: &str) -> &str {
    if path == ROOT { "" } else { path }
}

impl Shelf {
    pub fn new(cx: &mut Context<Main>) -> Self {
        Self { at: None, focus: cx.focus_handle(), press: None, scroll: ScrollHandle::new(), tab_scroll: ScrollHandle::new(), moved: false, body: Rc::default(), there: HashMap::new(), looked: None, looking: false }
    }
}

impl Main {
    /// Height that the shelf takes from the rest.
    pub(super) fn shelf_h(&self) -> f32 {
        if self.open.is_none() { 0.0 } else { MARGIN + STRIP + if self.layout.shelf_open { BODY } else { 0.0 } }
    }

    /// The tab on screen.
    pub(super) fn shelf_tab(&self) -> Option<u64> {
        let t = &self.shelves.tabs;
        t.iter().find(|t| t.id == self.prefs.shelf).or(t.first()).map(|t| t.id)
    }

    pub(super) fn show_shelf(&mut self, tab: u64) {
        self.prefs.shelf = tab;
        self.layout.shelf_open = true;
        if let Some(i) = self.shelves.tabs.iter().position(|t| t.id == tab) {
            self.shelf.tab_scroll.scroll_to_item(i);
        }
    }

    /// `at`: place in the tab; far off for the end.
    pub(super) fn add_to_shelf(&mut self, rels: &[String], tab: Option<u64>, at: usize, cx: &mut Context<Self>) {
        let v: Vec<Place> = rels.iter().filter_map(|r| match r.as_str() {
            "" => Some(Place::at(ROOT)),
            r if outside(r) => is_program(r).then(|| Place::at(r)),
            r => self.entries.get(r).map(Place::of),
        }).collect();
        if v.is_empty() {
            self.note = Some(if rels.iter().any(|r| outside(r)) { "プロジェクトの外から置けるのは、アプリ（.exe）とショートカット（.lnk）だけです" } else { "シェルフに置くフォルダやファイルを選んでください" }.into());
            return cx.notify();
        }
        let tab = tab.or(self.shelf_tab()).unwrap_or(0);
        let r = self.shelves.edit(|s| s.add(tab, at, &v));
        if let Some((id, n)) = self.kept(r, cx) {
            self.show_shelf(id);
            self.note = Some(format!("シェルフに {n} 件を追加しました"));
        } else if self.error.is_none() {
            self.note = Some("このシェルフにもうあります".into());
        }
    }

    /// What it is called on the shelf.
    pub(super) fn shelf_label(&self, i: &ShelfItem) -> String {
        if i.place.path == ROOT && i.name.is_none() { self.place_name("") } else { i.label().to_string() }
    }

    /// Whether something outside of the project is known to be gone.
    pub(super) fn shelf_lost(&self, path: &str) -> bool {
        self.shelf.there.get(path).is_some_and(|k| k.is_none())
    }

    /// Asks the disk now and then, away from the screen: a drive may sleep.
    fn look_for_programs(&mut self, items: &[ShelfItem], cx: &mut Context<Self>) {
        let v: Vec<String> = items.iter().map(|i| &i.place.path).filter(|p| outside(p)).cloned().collect();
        let fresh = self.shelf.looked.is_some_and(|t| t.elapsed() < LOOK_AGAIN) && v.iter().all(|p| self.shelf.there.contains_key(p));
        let Some(o) = self.open.as_ref().filter(|_| !v.is_empty() && !fresh && !self.shelf.looking) else { return };
        self.shelf.looking = true;
        let paths: Vec<_> = v.into_iter().map(|p| (o.project.abs(&p), p)).collect();
        let job = cx.background_executor().spawn(async move {
            paths.into_iter().map(|(at, p)| {
                let time = std::fs::metadata(at).ok().map(|m| m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64));
                (p, time)
            }).collect::<HashMap<_, _>>()
        });
        cx.spawn(async move |this, cx| {
            let there = job.await;
            let _ = this.update(cx, |m, cx| {
                (m.shelf.looking, m.shelf.looked) = (false, Some(std::time::Instant::now()));
                if m.shelf.there != there {
                    m.shelf.there = there;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn pick_apps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hwnd = self.hwnd;
        let job = cx.background_executor().spawn(async move { win::pick_files(hwnd, "シェルフに置くアプリやショートカットを選ぶ", true) });
        cx.spawn_in(window, async move |this, cx| {
            let v = job.await;
            let _ = this.update(cx, |m, cx| {
                if let Some(o) = m.open.as_ref().filter(|_| !v.is_empty()) {
                    let v: Vec<_> = v.iter().map(|p| o.project.rel(p)).collect();
                    m.add_to_shelf(&v, None, usize::MAX, cx)
                }
            });
        })
        .detach();
    }

    pub(super) fn pick_for_shelf(&mut self, files: bool, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = if files { "シェルフに置くファイルを選ぶ" } else { "シェルフに置くフォルダを選ぶ" };
        let rx = cx.prompt_for_paths(PathPromptOptions { files, directories: !files, multiple: true, prompt: Some(prompt.into()) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(p))) = rx.await {
                let _ = this.update(cx, |m, cx| {
                    let Some(o) = &m.open else { return };
                    let v: Vec<_> = p.iter().map(|p| o.project.rel(p)).collect();
                    m.add_to_shelf(&v, None, usize::MAX, cx)
                });
            }
        })
        .detach();
    }

    pub(super) fn new_shelf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let r = self.shelves.edit(|s| Some(s.add_tab()));
        if let Some(id) = self.kept(r, cx) {
            self.show_shelf(id);
            self.start_naming(SideRow::ShelfTab(id), window, cx);
        }
    }

    /// Asks first if there is something on it.
    pub(super) fn drop_shelf(&mut self, id: u64, asked: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.shelves.tab(id) else { return };
        if !asked && t.items.iter().any(|i| !i.is_bar()) {
            return self.show_dialog(Dialog::DropShelf { id }, window, cx);
        }
        let r = self.shelves.edit(|s| {
            let at = s.tabs.iter().position(|t| t.id == id)?;
            Some((at, s.tabs.remove(at)))
        });
        if let Some((at, tab)) = self.kept(r, cx) {
            self.shelf.at = None;
            self.took(format!("シェルフのタブ「{}」の削除", tab.name), Back::ShelfTab { at, tab });
        }
    }

    pub(super) fn unshelve(&mut self, tab: u64, path: &str, cx: &mut Context<Self>) {
        let r = self.shelves.edit(|s| s.remove(tab, path));
        if let Some((at, item)) = self.kept(r, cx) {
            self.took(format!("「{}」をシェルフから外す", self.shelf_label(&item)), Back::Shelf { tab, at, item });
        }
    }

    /// Before `before` on that tab, or at the end of the current one. `kind`: `BAR` or `GAP`.
    pub(super) fn add_bar(&mut self, tab: Option<u64>, before: &str, kind: &str, window: &mut Window, cx: &mut Context<Self>) {
        let tab = tab.or(self.shelf_tab()).unwrap_or(0);
        let r = self.shelves.edit(|s| {
            let at = s.tab(tab).and_then(|t| t.items.iter().position(|i| i.place.path == before)).unwrap_or(usize::MAX);
            s.add_bar(tab, at, kind)
        });
        if let Some((tab, path)) = self.kept(r, cx) {
            self.show_shelf(tab);
            self.shelf.at = Some(SideRow::ShelfItem(tab, path));
            window.focus(&self.shelf.focus, cx);
            self.shelf_reveal();
        }
    }

    pub(super) fn turn_bar(&mut self, tab: u64, path: &str, cx: &mut Context<Self>) {
        let r = self.shelves.edit(|s| s.turn_bar(tab, path));
        if let Some(new) = self.kept(r, cx) {
            self.shelf.at = Some(SideRow::ShelfItem(tab, new));
        }
    }

    pub(super) fn nudge_shelved(&mut self, tab: u64, path: &str, by: isize, cx: &mut Context<Self>) {
        let r = self.shelves.edit(|s| {
            let v = &s.tab(tab)?.items;
            let i = v.iter().position(|x| x.place.path == path)?;
            let to = i.checked_add_signed(by).filter(|n| *n < v.len())?;
            s.move_item(tab, path, tab, if by > 0 { to + 1 } else { to })
        });
        self.kept(r, cx);
        self.shelf.at = Some(SideRow::ShelfItem(tab, path.into()));
        self.shelf_reveal();
    }

    fn shelf_reveal(&self) {
        if let Some(SideRow::ShelfItem(tab, p)) = &self.shelf.at {
            if let Some(i) = self.shelves.tab(*tab).and_then(|t| t.items.iter().position(|x| x.place.path == *p)) {
                self.shelf.scroll.scroll_to_item(i);
            }
        }
    }

    pub(super) fn open_shelved(&mut self, tab: u64, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if is_bar(&path) {
            return;
        }
        window.focus(&self.focus, cx);
        self.open_link(Link::Shelf(tab), path, window, cx);
    }

    #[cfg(test)]
    pub(super) fn forget_programs(&mut self) {
        self.shelf.looked = None;
    }

    #[cfg(test)]
    pub(super) fn shelf_left(&self) -> Pixels {
        self.shelf.body.get().left()
    }

    #[cfg(test)]
    pub(super) fn shelf_tab_at(&self, i: usize) -> Point<Pixels> {
        self.shelf.tab_scroll.bounds_for_item(i).unwrap().center()
    }

    // ---- keyboard ----

    /// Goes to the shelf, where it was before or to its first item.
    pub(super) fn enter_shelf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.shelf_tab() else { return self.leave_shelf(false, window, cx) };
        let ok = self.shelf.at.as_ref().is_some_and(|r| match r {
            SideRow::ShelfTab(i) => *i == tab,
            SideRow::ShelfItem(i, p) => *i == tab && self.shelves.tab(tab).is_some_and(|t| t.items.iter().any(|x| x.place.path == *p)),
            _ => false,
        });
        if !ok || !self.layout.shelf_open {
            let first = self.shelves.tab(tab).and_then(|t| t.items.first()).filter(|_| self.layout.shelf_open);
            self.shelf.at = Some(first.map_or(SideRow::ShelfTab(tab), |i| SideRow::ShelfItem(tab, i.place.path.clone())));
        }
        window.focus(&self.shelf.focus, cx);
        cx.notify();
    }

    fn leave_shelf(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        if back { self.enter_side(window, cx) } else { window.focus(&self.focus, cx) }
        cx.notify();
    }

    pub(super) fn shelf_key(&mut self, e: &KeyDownEvent, cmd: Option<&'static crate::keys::Command>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (k, m) = (e.keystroke.key.as_str(), e.keystroke.modifiers);
        let moves = m.alt && ["left", "right"].contains(&k);
        if m.control && ["z", "y"].contains(&k) || cmd.is_some_and(|c| c.anywhere) && !moves {
            return false;
        }
        cx.stop_propagation();
        let at = self.shelf.at.clone();
        let (Some(at), false) = (at, k == "escape" || k == "tab") else {
            self.leave_shelf(k == "tab" && m.shift, window, cx);
            return true;
        };
        let by: isize = if k == "left" { -1 } else { 1 };
        match (k, &at) {
            ("left" | "right", SideRow::ShelfItem(tab, p)) => {
                let Some(t) = self.shelves.tab(*tab) else { return true };
                let Some(i) = t.items.iter().position(|x| x.place.path == *p) else { return true };
                let Some(to) = i.checked_add_signed(by).filter(|n| *n < t.items.len()) else { return true };
                if m.alt {
                    let (tab, p) = (*tab, p.clone());
                    self.nudge_shelved(tab, &p, by, cx);
                } else {
                    self.shelf.at = Some(SideRow::ShelfItem(*tab, t.items[to].place.path.clone()));
                    self.shelf_reveal();
                }
            }
            ("left" | "right", SideRow::ShelfTab(id)) => {
                let id = *id;
                let Some(i) = self.shelves.tabs.iter().position(|t| t.id == id) else { return true };
                let Some(to) = i.checked_add_signed(by).filter(|n| *n < self.shelves.tabs.len()) else { return true };
                if m.alt {
                    self.move_shelf(id, if by > 0 { to + 1 } else { to }, cx);
                } else {
                    let id = self.shelves.tabs[to].id;
                    self.show_shelf(id);
                    self.shelf.at = Some(SideRow::ShelfTab(id));
                }
            }
            ("up", SideRow::ShelfItem(tab, _)) => self.shelf.at = Some(SideRow::ShelfTab(*tab)),
            ("down" | "enter", SideRow::ShelfTab(tab)) => {
                self.layout.shelf_open = true;
                if let Some(i) = self.shelves.tab(*tab).and_then(|t| t.items.first()) {
                    self.shelf.at = Some(SideRow::ShelfItem(*tab, i.place.path.clone()));
                }
            }
            ("enter", SideRow::ShelfItem(tab, p)) => self.open_shelved(*tab, p.clone(), window, cx),
            (_, SideRow::ShelfItem(_, p)) if cmd.is_some_and(|c| c.id == "rename") && is_bar(p) => {}
            _ if cmd.is_some_and(|c| c.id == "rename") => self.start_naming(at, window, cx),
            ("delete", SideRow::ShelfTab(id)) if !m.modified() => self.drop_shelf(*id, false, window, cx),
            ("delete", SideRow::ShelfItem(tab, p)) if !m.modified() => {
                let (tab, p) = (*tab, p.clone());
                let i = self.shelves.tab(tab).and_then(|t| t.items.iter().position(|x| x.place.path == p)).unwrap_or(0);
                self.unshelve(tab, &p, cx);
                let near = self.shelves.tab(tab).and_then(|t| t.items.get(i).or(t.items.last())).map(|x| x.place.path.clone());
                self.shelf.at = Some(near.map_or(SideRow::ShelfTab(tab), |p| SideRow::ShelfItem(tab, p)));
            }
            ("menu", _) => self.shelf_context(&at, window, cx),
            ("f10", _) if m.shift => self.shelf_context(&at, window, cx),
            _ => {}
        }
        cx.notify();
        true
    }

    fn shelf_context(&mut self, at: &SideRow, window: &mut Window, cx: &mut Context<Self>) {
        match at {
            SideRow::ShelfTab(id) => {
                let b = self.shelves.tabs.iter().position(|t| t.id == *id).and_then(|i| self.shelf.tab_scroll.bounds_for_item(i));
                self.open_context(On::ShelfTab, vec![id.to_string()], b.map_or(point(px(60.0), px(60.0)), |b| b.center() + self.shelf.tab_scroll.offset()), window, cx);
            }
            SideRow::ShelfItem(tab, p) => {
                let b = self.shelves.tab(*tab).and_then(|t| t.items.iter().position(|i| i.place.path == *p)).and_then(|i| self.shelf.scroll.bounds_for_item(i));
                self.open_context(On::Shelf(*tab), vec![p.clone()], b.map_or(point(px(60.0), px(80.0)), |b| b.center() + self.shelf.scroll.offset()), window, cx);
            }
            _ => {}
        }
    }

    // ---- dragging ----

    fn move_shelf(&mut self, id: u64, to: usize, cx: &mut Context<Self>) {
        let r = self.shelves.edit(|s| {
            let i = s.tabs.iter().position(|t| t.id == id)?;
            shift(&mut s.tabs, i, to)
        });
        self.kept(r, cx);
    }

    /// Moves the current shelf tab along with the mouse.
    pub(super) fn drag_shelf(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some(id) = self.shelf_tab().filter(|_| !self.shelf.moved) else { return };
        let bounds: Option<Vec<_>> = (0..self.shelves.tabs.len()).map(|i| self.shelf.tab_scroll.bounds_for_item(i)).map(|b| b.map(|b| (f32::from(b.left()), f32::from(b.size.width)))).collect();
        let (Some(b), Some(at)) = (bounds, self.shelves.tabs.iter().position(|t| t.id == id)) else { return };
        let to = work::drop_place(&b, at, f32::from(x - self.shelf.tab_scroll.offset().x));
        if to != at {
            self.shelf.moved = true;
            self.move_shelf(id, if to > at { to + 1 } else { to }, cx);
        }
    }

    pub(super) fn pick_up_shelved(&mut self, tab: u64, path: String, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(o) = &self.open else { return };
        // Even something lost can be put in order.
        let paths = self.entries.get(&path).map(|e| o.project.abs(&e.rel)).into_iter().collect();
        self.carry = Some(Carry { paths, at: e.position, outside: false, keys: (e.modifiers.control, e.modifiers.shift), shelf: Some((tab, path)), link: false });
        cx.notify();
    }

    /// Before which item of the current tab something let go at `at` would come, and where to draw a line for it.
    pub(super) fn shelf_gap(&self, at: Point<Pixels>) -> (usize, Bounds<Pixels>) {
        let (body, off) = (self.shelf.body.get(), self.shelf.scroll.offset().x);
        let n = self.shelf_tab().and_then(|t| self.shelves.tab(t)).map_or(0, |t| t.items.len());
        let b: Vec<_> = (0..n).map_while(|i| self.shelf.scroll.bounds_for_item(i)).collect();
        let i = b.iter().position(|b| at.x < b.center().x + off).unwrap_or(n);
        let x = match (b.get(i), b.last()) {
            (Some(b), _) => b.left() + off - s(3.0),
            (None, Some(b)) => b.right() + off + s(1.0),
            _ => body.left() + s(5.0),
        };
        let x = x.clamp(body.left(), (body.right() - px(2.0)).max(body.left()));
        (i, Bounds::new(point(x, body.top() + s(4.0)), size(px(2.0), s(46.0))))
    }

    /// `to`: the zone of the shelf, or of one of its tabs.
    pub(super) fn drop_on_shelf(&mut self, to: &str, c: Carry, cx: &mut Context<Self>) {
        let (own, at) = (self.shelf_tab(), self.shelf_gap(c.at).0);
        let tab = to.strip_prefix(TO_SHELF).and_then(|t| t.strip_prefix('/')).and_then(|t| t.parse::<u64>().ok());
        let at = if tab.is_some() { usize::MAX } else { at };
        let tab = tab.or(own);
        let Some((from, path)) = c.shelf else {
            let Some(o) = &self.open else { return };
            let v: Vec<_> = c.paths.iter().map(|p| o.project.rel(p)).collect();
            return self.add_to_shelf(&v, tab, at, cx);
        };
        let Some(tab) = tab else { return };
        let r = self.shelves.edit(|s| s.move_item(from, &path, tab, at));
        if self.kept(r, cx).is_none() && from != tab && self.error.is_none() {
            self.note = Some("そのシェルフにもうあります".into());
        }
    }

    // ---- drawing ----

    pub(super) fn shelf_panel(&mut self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        self.shelf.moved = false;
        let (open, now) = (self.layout.shelf_open, self.shelf_tab());
        let here = self.shelf.focus.is_focused(window);
        let ring = |r: &SideRow| if here && self.shelf.at.as_ref() == Some(r) { rgb(t.focus) } else { rgba(0) };
        let head = div().id("shelf-head").flex_none().h(s(24.0)).pl(s(2.0)).pr(s(10.0)).flex().items_center().gap(s(4.0)).cursor_pointer().text_size(s(t.size_small)).font_weight(FontWeight::BOLD).text_color(rgb(t.heading))
            .tooltip(tip(if open { "シェルフをたたむ" } else { "シェルフを開く" })).hover(|x| x.text_color(rgb(t.strong)))
            .child(icon(if open { "down" } else { "right" }, 9.0, t.dim)).child("シェルフ")
            .on_click(cx.listener(|m, _, _, cx| {
                m.layout.shelf_open = !m.layout.shelf_open;
                cx.notify();
            }));
        let tabs: Vec<_> = self.shelves.tabs.iter().map(|tab| {
            let (id, on, row) = (tab.id, now == Some(tab.id), SideRow::ShelfTab(tab.id));
            let d = div().id(("shelf-tab", id as usize)).relative().flex_none().h(s(24.0)).max_w(s(180.0)).flex().items_center().px(s(11.0)).rounded_t(s(3.0)).border_1().border_color(ring(&row)).text_size(s(t.size_small)).text_color(rgb(if on { t.strong } else { t.dim }))
                .when(on, |d| d.bg(rgb(t.shelf))).when(!on, |d| d.hover(|x| x.bg(rgb(t.side))));
            if self.naming.as_ref() == Some(&row) {
                return d.px(s(2.0)).child(self.name_box().h(s(20.0)).w(s(110.0)));
            }
            d.children(self.zone(&format!("{TO_SHELF}/{id}"), cx)).child(text(tab.name.clone()).min_w_0()).tooltip(tip(format!("{}（{} 件）{}", tab.name, tab.items.iter().filter(|i| !i.is_bar()).count(), self.rename_hint("名前を変更"))))
                .on_mouse_down(MouseButton::Left, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    if e.click_count == 2 {
                        return m.start_naming(SideRow::ShelfTab(id), w, cx);
                    }
                    w.focus(&m.shelf.focus, cx);
                    m.shelf.at = Some(SideRow::ShelfTab(id));
                    m.drag = Some(Drag::Shelf);
                    m.show_shelf(id);
                    cx.notify();
                }))
                .on_mouse_down(MouseButton::Right, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    m.show_shelf(id);
                    m.open_context(On::ShelfTab, vec![id.to_string()], e.position, w, cx)
                }))
        }).collect();
        let strip = div().h(s(STRIP)).flex_none().pt(s(3.0)).px(s(8.0)).flex().items_center().gap(s(2.0)).bg(rgb(t.shelf_tabs)).rounded_t(s(t.r_panel)).when(!open, |d| d.rounded_b(s(t.r_panel)))
            .child(div().absolute().size_0().track_focus(&self.shelf.focus))
            .child(head)
            .child(div().id("shelf-tabs").min_w_0().flex().gap(s(2.0)).overflow_x_scroll().track_scroll(&self.shelf.tab_scroll).children(tabs))
            .child(icon_button("shelf-new", "plus", "シェルフのタブを追加", false).on_click(cx.listener(|m, _, w, cx| m.new_shelf(w, cx))));
        div().flex_none().mx(s(MARGIN)).mt(s(MARGIN)).child(strip).children(open.then(|| self.shelf_body(now, window, cx)))
    }

    fn shelf_body(&mut self, now: Option<u64>, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let items = now.and_then(|n| self.shelves.tab(n)).map_or(vec![], |t| t.items.clone());
        let (here, tab, empty) = (self.shelf.focus.is_focused(window), now.unwrap_or(0), items.is_empty());
        let scale = window.scale_factor();
        self.look_for_programs(&items, cx);
        let items: Vec<_> = items.into_iter().enumerate().map(|(i, it)| {
            let path = it.place.path.clone();
            let row = SideRow::ShelfItem(tab, path.clone());
            let on = self.shelf.at.as_ref() == Some(&row);
            if is_bar(&path) {
                let line = path.starts_with(BAR);
                let light = rgba(0xffffff14);
                let edge = if on && here { rgb(t.focus) } else if on { rgb(t.accent) } else { rgba(0) };
                let (p1, p2) = (path.clone(), path);
                return div().id(("shelved", i)).relative().flex_none().w(s(if line { 11.0 } else { 18.0 })).h(s(46.0)).flex().items_center().justify_center().rounded(s(t.r_button)).border_1().border_color(edge)
                    .when(on, |d| d.bg(light)).when(!line && !on, |d| d.hover(|x| x.bg(light)))
                    .when(line, |d| d.child(div().w(px(t.bar_w)).h(s(34.0)).bg(rgb(t.bar))))
                    .tooltip(tip(format!("{}　ドラッグか Alt+←→ で移動、Delete で削除、右クリックでメニュー", it.label())))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                        cx.stop_propagation();
                        w.focus(&m.shelf.focus, cx);
                        m.shelf.at = Some(SideRow::ShelfItem(tab, p1.clone()));
                        m.shelf.press = Some((e.position, tab, p1.clone()));
                        cx.notify();
                    }))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                        cx.stop_propagation();
                        m.shelf.at = Some(SideRow::ShelfItem(tab, p2.clone()));
                        m.open_context(On::Shelf(tab), vec![p2.clone()], e.position, w, cx)
                    }));
            }
            let e = self.entries.get(&path).cloned();
            let (root, away) = (path == ROOT, outside(&path));
            let lost = if away { self.shelf_lost(&path) } else { self.loaded && e.is_none() && !root };
            let label = self.shelf_label(&it);
            let program = is_program(&path) && !lost && (away || e.as_ref().is_some_and(|e| e.kind != Kind::Dir && !e.online));
            let key = e.as_ref().map(|e| e.key).or(self.shelf.there.get(&path).copied().flatten());
            let at = self.open.as_ref().map(|o| o.project.abs(real(&path)));
            let pic = match &e {
                _ if root => icon("folder", 22.0, self.tint("")).into_any_element(),
                // Windows has the icon once it is known that the program is there.
                _ if program && key.is_some() => div().size(s(24.0)).flex_none().child(self.file_icon(&at.unwrap_or_default(), key.unwrap_or(0), true, f32::from(s(24.0)), scale)).into_any_element(),
                _ if away => icon("file", 22.0, t.dim).into_any_element(),
                Some(e) if e.kind == Kind::Dir => icon("folder", 22.0, self.tint(&path)).into_any_element(),
                Some(e) => {
                    let e = e.clone();
                    div().size(s(22.0)).flex_none().rounded(px(2.0)).overflow_hidden().bg(rgb(t.thumb)).child(self.picture(&e, f32::from(s(22.0)), scale)).into_any_element()
                }
                None => icon(if it.place.is_file() { "file" } else { "folder" }, 22.0, t.dim).into_any_element(),
            };
            let edge = if on && here { t.focus } else if lost { t.lost_edge } else if on { t.accent } else { t.item_edge };
            let d = div().id(("shelved", i)).relative().flex_none().w(s(66.0)).h(s(46.0)).flex().flex_col().items_center().justify_center().gap(s(3.0)).px(s(2.0)).rounded(s(t.r_button)).border_1().border_color(rgb(edge))
                .bg(rgb(if on { t.selected } else { t.raised })).text_size(s(t.size_tiny)).line_height(s(14.0)).text_color(rgb(if lost { t.faint } else { t.text })).child(pic);
            if self.naming.as_ref() == Some(&row) {
                return d.child(self.name_box().flex_none().w(s(60.0)).h(s(16.0)).px(px(1.0)));
            }
            let full = self.open.as_ref().map_or(String::new(), |o| o.project.display_path(real(&path), self.prefs.full_paths || root));
            let zone = e.filter(|e| e.kind == Kind::Dir && self.carry.as_ref().is_some_and(|c| c.shelf.is_none())).and_then(|_| self.zone(&path, cx));
            let (p1, p2) = (path.clone(), path);
            d.child(text(label).max_w(s(62.0)))
                // Beside the middle it is put next to the folder, not into it.
                .children(zone.map(|z| div().absolute().top_0().bottom_0().left(s(15.0)).right(s(15.0)).child(z)))
                .when(lost, |d| d.child(div().absolute().top_0().right(s(3.0)).text_color(rgb(t.warn)).text_size(s(t.size_small)).child("⚠")))
                .when(!on, |d| d.hover(|x| x.bg(rgb(t.hover))))
                .tooltip(tip(if lost { format!("見つかりません: {full}") } else { format!("{full}　{}{}", if program { "ダブルクリックで起動" } else { "ダブルクリックで開く" }, self.rename_hint("表示名を変更")) }))
                .on_mouse_down(MouseButton::Left, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    if e.click_count == 2 {
                        return m.open_shelved(tab, p1.clone(), w, cx);
                    }
                    w.focus(&m.shelf.focus, cx);
                    m.shelf.at = Some(SideRow::ShelfItem(tab, p1.clone()));
                    m.shelf.press = Some((e.position, tab, p1.clone()));
                    cx.notify();
                }))
                .on_mouse_down(MouseButton::Right, cx.listener(move |m, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    m.shelf.at = Some(SideRow::ShelfItem(tab, p2.clone()));
                    m.open_context(On::Shelf(tab), vec![p2.clone()], e.position, w, cx)
                }))
        }).collect();
        let add = div().id("shelf-add").flex_none().h(s(46.0)).px(s(12.0)).flex().items_center().rounded(s(t.r_button)).border_1().border_dashed().border_color(rgb(t.popup_edge)).text_size(s(t.size_small)).text_color(rgb(t.dim)).cursor_pointer()
            .hover(|x| x.bg(rgb(t.raised)))
            .child(div().child("＋ 追加…").when(empty, |d| d.child("よく使うフォルダやアセットを、ここへドラッグして置けます（右クリックの「シェルフに追加」でも）")))
            .on_click(cx.listener(|m, e: &ClickEvent, w, cx| m.open_context(On::ShelfAdd, vec![], e.position(), w, cx)));
        let at = self.shelf.body.clone();
        let zone = self.zone(TO_SHELF, cx);
        div().relative().h(s(BODY)).flex_none().bg(rgb(t.shelf)).rounded_b(s(t.r_panel))
            .child(canvas(move |b, _, _| at.set(b), |_, _, _, _| {}).absolute().size_full())
            .children(zone)
            .child(div().id("shelf-items").size_full().px(s(8.0)).flex().items_center().gap(s(4.0)).overflow_x_scroll().track_scroll(&self.shelf.scroll).children(items).child(add))
            .on_mouse_down(MouseButton::Right, cx.listener(|m, e: &MouseDownEvent, w, cx| m.open_context(On::ShelfAdd, vec![], e.position, w, cx)))
    }

    /// Pictures of files on the shelf.
    pub(super) fn shelf_files(&self) -> impl Iterator<Item = &Entry> {
        let tab = self.shelf_tab().filter(|_| self.layout.shelf_open).and_then(|t| self.shelves.tab(t));
        tab.into_iter().flat_map(|t| &t.items).filter_map(|i| self.entries.get(&i.place.path))
    }
}
