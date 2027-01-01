//! Title bar, status bar, the split between the panels, and pieces shared by all parts.
use super::help::Layer;
use super::tabs::TABS_H;
use super::*;

pub(super) const SIDE: Range<f32> = 160.0..360.0;
pub(super) const DETAILS: Range<f32> = 240.0..520.0;
const STRIP: f32 = 30.0;
pub(super) const TITLE_H: f32 = 40.0;
const STATUS_H: f32 = 22.0;
/// The button for the project has its label in windows at least this wide.
const LABEL_FROM: f32 = 1100.0;
/// Smallest width and height of one of two panes.
const HALF: (f32, f32) = (220.0, 160.0);
/// Space around and between the panels.
pub(super) const MARGIN: f32 = 4.0;
/// The panels give way before the file pane gets narrower than this.
const MIN_PANE: f32 = 440.0;

/// What a pressed mouse button is moving.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Drag {
    Slider,
    Side,
    Details,
    /// The border between two panes.
    Ratio,
    /// The pressed tab.
    Tab,
    /// The current tab of the shelf.
    Shelf,
    /// Between two parts of the shelf.
    ShelfEdge,
    /// The selected favourite, or a heading of the side bar.
    SideRow,
    /// A tool of the panes, while they are put in order.
    Part,
    /// A head of the list.
    Column,
    /// The border of a column.
    Width,
    /// A line of a list in the settings.
    SetRow,
}

thread_local! {
    /// A menu is open: help texts would lie on top of it.
    static QUIET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = th();
        if QUIET.get() {
            return div();
        }
        div().pt(s(14.0)).pl(s(6.0)).child(
            div().px(s(8.0)).py(s(4.0)).max_w(s(520.0)).rounded(s(t.r_button)).bg(rgb(t.raised)).border_1().border_color(rgb(t.raised_edge))
                .shadow_md().font(t.font.clone()).text_size(s(t.size_small)).text_color(rgb(t.item)).child(self.0.clone()),
        )
    }
}

pub(super) fn tip(t: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let t = t.into();
    move |_, cx| cx.new(|_| Tip(t.clone())).into()
}

/// A colour from each of the upper corners.
pub(super) fn glow([a, b]: [u32; 2], k: f32) -> [Div; 2] {
    [(135.0, a), (225.0, b)].map(|(angle, c)| {
        let at = |k: f32| rgba(c << 8 | (k * 255.0).round() as u32);
        div().absolute().inset_0().bg(linear_gradient(angle, linear_color_stop(at(k), 0.0), linear_color_stop(at(0.0), 0.62)))
    })
}

pub(super) fn text(t: impl Into<SharedString>) -> Div {
    div().truncate().child(t.into())
}

/// To minimize, maximize or close.
pub(super) fn window_button(name: &'static str, area: WindowControlArea, hover: u32) -> Stateful<Div> {
    div().id(name).flex_none().w(s(44.0)).h_full().flex().items_center().justify_center().occlude().window_control_area(area)
        .hover(move |x| x.bg(rgb(hover))).child(icon(name, 14.0, th().text))
}

pub(super) fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    let t = th();
    div()
        .id(id)
        .flex_none()
        .h(s(24.0))
        .px(s(8.0))
        .flex()
        .items_center()
        .rounded(s(t.r_button))
        .bg(rgb(t.raised))
        .border_1()
        .border_color(rgb(t.raised_edge))
        .text_color(rgb(t.item))
        .text_size(s(t.size_list))
        .group(LIT).hover(|x| x.bg(rgb(t.hover)))
        .cursor_pointer()
        .child(text(label).min_w_0())
}

pub(super) fn icon_button(id: impl Into<ElementId>, name: &'static str, help: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    let (t, help): (_, SharedString) = (th(), help.into());
    div()
        .id(id)
        .flex_none()
        .size(s(24.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(s(t.r_button))
        .when(on, |d| d.bg(rgb(t.selected)))
        .group(LIT).hover(|x| x.bg(rgb(t.hover)))
        .cursor_pointer()
        .when(!help.is_empty(), |d| d.tooltip(tip(help)))
        .child(icon(name, 14.0, if on { t.item } else { t.dim }))
}

/// The tinted band with a coloured title that heads every section.
pub(super) fn band(title: impl Into<SharedString>) -> Div {
    let t = th();
    div()
        .flex_none()
        .flex()
        .items_center()
        .min_h(s(26.0))
        .rounded(s(t.r_band))
        .bg(rgb(t.band))
        .text_color(rgb(t.heading))
        .text_size(s(t.size_small))
        .font_weight(FontWeight::BOLD)
        .child(text(title).min_w_0().flex_1())
}

/// One line in a menu.
pub(super) fn choice(id: impl Into<ElementId>, name: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    let t = th();
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(s(6.0))
        .min_h(s(26.0))
        .px(s(8.0))
        .text_size(s(t.size_list))
        .group(LIT).hover(|x| x.bg(rgb(t.hover)))
        .cursor_pointer()
        .child(div().w(s(12.0)).flex_none().child(if on { "✓" } else { "" }))
        .child(text(name).min_w_0())
}

impl Main {
    /// Opens `menu`, or closes it when it was open at the time of the press.
    pub(super) fn toggle_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        self.close_quick(cx); // the viewer's window would cover the menu
        let was = std::mem::replace(&mut self.menu_before, Menu::None);
        self.menu = if self.menu == menu || was == menu { Menu::None } else { menu };
        cx.notify();
    }

    /// The list below an element that opens `menu`; stays inside the window.
    pub(super) fn popup(&self, open: bool, right: bool, width: f32, rows: impl FnOnce(&mut Context<Self>) -> Vec<AnyElement>, cx: &mut Context<Self>) -> Option<Div> {
        if !open {
            return None;
        }
        let t = th();
        let list = div()
            .id("menu-list")
            .occlude()
            .w(s(width))
            // In a low window with everything enlarged, less.
            .max_h(s(420.0).min(self.tall - px(12.0)))
            .overflow_y_scroll()
            .py(s(4.0))
            .bg(rgb(t.raised))
            .border_1()
            .border_color(rgb(t.raised_edge))
            .rounded(s(t.r_band))
            .shadow_lg()
            .text_color(rgb(t.item))
            .on_mouse_down_out(cx.listener(|m, _, _, cx| {
                m.menu_before = std::mem::replace(&mut m.menu, Menu::None);
                cx.notify();
            }))
            .children(rows(cx));
        let corner = if right { Anchor::TopRight } else { Anchor::TopLeft };
        let at = div().absolute().top(s(27.0));
        let at = if right { at.right_0() } else { at.left_0() };
        Some(at.child(deferred(anchored().anchor(corner).snap_to_window_with_margin(px(6.0)).child(list)).with_priority(1)))
    }

    /// In a small window, or with everything enlarged, there may be no room for it.
    pub(super) fn details_shown(&self, window: &Window) -> bool {
        self.layout.details_open && f32::from(window.viewport_size().width) / th().scale + 0.5 >= SIDE.start + DETAILS.start + 4.0 * MARGIN + 2.0 * HALF.0 + MARGIN
    }

    /// Width between the side bar and the details panel.
    pub(super) fn pane_room(&self, window: &Window) -> f32 {
        self.center(window).0
    }

    /// Widths of the side bar and the details panel that leave room for the files.
    pub(super) fn panels(&self, window: &Window) -> (f32, f32) {
        let total = f32::from(window.viewport_size().width) / th().scale;
        let l = &self.layout;
        let open = self.details_shown(window);
        let (mut side, mut details) = (l.side, if self.setup_front() { 0.0 } else if open { l.details } else { STRIP });
        let mut over = side + details + 4.0 * MARGIN + MIN_PANE.max(2.0 * HALF.0 + MARGIN) - total;
        if open && !self.setup_front() && over > 0.0 {
            let give = over.min(details - DETAILS.start);
            (details, over) = (details - give, over - give);
        }
        side -= over.clamp(0.0, side - SIDE.start);
        (side, details)
    }

    /// The area that the panes of a tab share.
    fn center(&self, window: &Window) -> (f32, f32) {
        let (side, details) = self.panels(window);
        let v = window.viewport_size();
        (f32::from(v.width) / th().scale - side - details - 4.0 * MARGIN, f32::from(v.height) / th().scale - TITLE_H - self.shelf_h() - STATUS_H - 2.0 * MARGIN - TABS_H)
    }

    pub(super) fn pane_size(&self, i: usize, window: &Window) -> (f32, f32) {
        let (w, h) = self.center(window);
        let t = self.tabs.tab();
        match (t.panes.len(), t.vertical) {
            (1, _) => (w, h),
            (_, false) => (halves(w, t.ratio, HALF.0)[i], h),
            (_, true) => (w, halves(h, t.ratio, HALF.1)[i]),
        }
    }

    /// Width inside the pane's border.
    pub(super) fn pane_width(&self, i: usize, window: &Window) -> f32 {
        self.pane_size(i, window).0 - 2.0
    }

    pub(super) fn mouse_drag(&mut self, e: &MouseMoveEvent, window: &Window, cx: &mut Context<Self>) {
        let (x, total) = (f32::from(e.position.x) / th().scale, f32::from(window.viewport_size().width) / th().scale);
        match self.drag {
            Some(Drag::Slider) => return self.slide(e.position.x, cx),
            Some(Drag::Side) => self.layout.side = (x - 1.5 * MARGIN).clamp(SIDE.start, SIDE.end).round(),
            Some(Drag::Details) => self.layout.details = (total - x - 1.5 * MARGIN).clamp(DETAILS.start, DETAILS.end).round(),
            Some(Drag::Tab) => return self.drag_tab(e.position, cx),
            Some(Drag::Ratio) => {
                let ((side, _), (w, h)) = (self.panels(window), self.center(window));
                let y = f32::from(e.position.y) / th().scale - TITLE_H - self.shelf_h() - MARGIN - TABS_H;
                let t = self.tabs.tab_mut();
                let (at, len, min) = if t.vertical { (y, h, HALF.1) } else { (x - side - 2.0 * MARGIN, w, HALF.0) };
                let want = (at - MARGIN / 2.0) / (len - MARGIN);
                t.ratio = halves(len, want, min)[0] / (len - MARGIN);
            }
            Some(Drag::Shelf) => return self.drag_shelf(e.position, cx),
            Some(Drag::ShelfEdge) => return self.drag_part_edge(e.position.x, window, cx),
            Some(Drag::SideRow) => return self.drag_side(e.position, cx),
            Some(Drag::Width) => return self.drag_edge(e.position.x, cx),
            Some(Drag::Part | Drag::Column | Drag::SetRow) | None => return,
        }
        cx.notify();
    }

    fn splitter(&self, which: Drag, cx: &mut Context<Self>) -> Stateful<Div> {
        let on = self.drag == Some(which);
        let flat = which == Drag::Ratio && self.tabs.tab().vertical;
        let grip = div().id("grip").absolute().occlude();
        let grip = if flat {
            grip.left_0().top(s(-2.0)).h(s(MARGIN + 4.0)).w_full().cursor_row_resize()
        } else {
            grip.top_0().left(s(-2.0)).w(s(MARGIN + 4.0)).h_full().cursor_col_resize()
        };
        // Wider than the gap it sits in, so that it is easy to grab.
        div()
            .id(match which {
                Drag::Side => "split-side",
                Drag::Details => "split-details",
                _ => "split-panes",
            })
            .flex_none()
            .when(flat, |d| d.h(s(MARGIN)).w_full())
            .when(!flat, |d| d.w(s(MARGIN)).h_full())
            .relative()
            .child(
                grip
                    .when(on, |d| d.bg(rgb(th().accent)))
                    .hover(|x| x.bg(rgb(th().accent)))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |m, e: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        if e.click_count == 2 {
                            let d = Layout::default();
                            match which {
                                Drag::Side => m.layout.side = d.side,
                                Drag::Details => m.layout.details = d.details,
                                _ => m.tabs.tab_mut().ratio = 0.5,
                            }
                        } else {
                            m.drag = Some(which);
                        }
                        cx.notify();
                    })),
            )
    }

    fn title_bar(&mut self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = th();
        let max = if window.is_maximized() { "restore" } else { "maximize" };
        let name = self.open.as_ref().map_or("プロジェクトなし".to_string(), |o| o.project.name.clone());
        let project = div().relative().flex_none().occlude()
            .child(button("project", format!("{name} ▾")).max_w(s(200.0)).on_click(cx.listener(|m, _, _, cx| m.toggle_menu(Menu::Project, cx))))
            .children(self.project_menu(cx));
        div()
            .flex_none()
            .h(s(TITLE_H))
            .flex()
            .items_center()
            .bg(t.sheer(t.title, 0.18))
            .border_b_1()
            .border_color(rgb(t.edge))
            .window_control_area(WindowControlArea::Drag)
            .child(
                div().flex_none().flex().items_center().gap(s(6.0)).pl(s(12.0)).pr(s(16.0)).child(div().flex_none().debug_selector(|| "logo".into()).child(icon("logo", 20.0, t.logo)))
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(rgb(t.strong)).child("Loom")),
            )
            .child(div().flex_1().min_w_0().flex().justify_center().children(self.open.is_some().then(|| if self.ue_front() { self.materials_search(window, cx) } else { self.search_box(window, cx) })))
            .child(div().w(s(16.0)).flex_none())
            .children(self.open.is_some().then(|| div().flex_none().occlude().pr(s(8.0)).child(icon_button("pack", "pack", words::PACK, false).debug_selector(|| "pack".into()).on_click(cx.listener(|m, _, _, cx| m.open_pack(None, cx))))))
            .children((f32::from(window.viewport_size().width) / t.scale >= LABEL_FROM).then(|| div().flex_none().pr(s(8.0)).text_size(s(t.size_list)).quiet(t.dim).child("プロジェクト")))
            .child(project)
            .child(div().w(s(8.0)).flex_none())
            .child(window_button("minimize", WindowControlArea::Min, t.hover))
            .child(window_button(max, WindowControlArea::Max, t.hover))
            .child(window_button("close", WindowControlArea::Close, t.close))
    }

    fn project_menu(&self, cx: &mut Context<Self>) -> Option<Div> {
        self.popup(self.menu == Menu::Project, true, 420.0, |cx| {
            let row = |id: usize, t: String, on| choice(("recent", id), t, on);
            let mut rows = vec![row(0, "フォルダを開く…".into(), false).on_click(cx.listener(|m, _, w, cx| m.pick_folder(w, cx))).into_any_element()];
            rows.push(div().h(px(1.0)).my(s(4.0)).bg(rgb(th().raised_edge)).into_any_element());
            let now = self.open.as_ref().map(|o| &o.project.root);
            rows.extend(self.recent.roots.iter().enumerate().map(|(i, r)| {
                let path = r.clone();
                row(i + 1, r.to_string_lossy().into_owned(), now == Some(r))
                    .on_click(cx.listener(move |m, _, w, cx| m.open_project(path.clone(), w, cx)))
                    .into_any_element()
            }));
            rows
        }, cx)
    }

    fn status_bar(&self) -> Div {
        let t = th();
        let left = self.open.as_ref().map_or(String::new(), |_| {
            format!("{}　·　プロジェクト全体 {} アセット", self.place_text(&self.tabs.cur().p.folder), listing::thousands(self.assets as u64))
        });
        let right = self.open.as_ref().map(|_| {
            // Nothing to say once all is done.
            let index = (!self.indexed).then(|| "読み込み中…".to_string());
            let pictures = (self.pending > 0).then(|| format!("サムネイル生成 残り {} 件", listing::thousands(self.pending as u64)));
            index.into_iter().chain(pictures).collect::<Vec<_>>().join("　·　")
        });
        let (message, color) = match (&self.error, &self.note) {
            (Some(e), _) => (e.clone(), t.warn),
            (None, Some(n)) => (n.clone(), t.text),
            _ => (String::new(), t.faint),
        };
        div()
            .flex_none()
            .h(s(STATUS_H))
            .flex()
            .items_center()
            .gap(s(16.0))
            .px(s(12.0))
            .bg(t.sheer(t.window, 0.0))
            .quiet(t.faint)
            .text_size(s(t.size_small))
            .child(text(left).min_w_0())
            .child(text(message).flex_1().flex_shrink_0().min_w_0().text_center().text_color(rgb(color)))
            .children(right.map(|r| div().flex_none().child(r)))
    }
}

/// Sizes of two panes with a border between them, neither below `min` as long as there is room.
fn halves(total: f32, ratio: f32, min: f32) -> [f32; 2] {
    let t = total - MARGIN;
    let min = min.min(t / 2.0);
    let a = (t * ratio).round().clamp(min, t - min);
    [a, t - a]
}

impl Render for Main {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(t) = self.typed.take() {
            window.on_next_frame(move |_, _| log(|| format!("result shown after {:.0} ms", t.elapsed().as_secs_f64() * 1e3)));
        }
        self.dots = window.scale_factor();
        self.tall = window.viewport_size().height;
        let begun = std::time::Instant::now();
        let timed = [Drag::Width, Drag::ShelfEdge, Drag::Column, Drag::Tab, Drag::SideRow].iter().any(|d| self.drag == Some(*d));
        QUIET.set(self.context.is_some() || self.menu != Menu::None || self.carry.is_some() || matches!(self.drag, Some(Drag::Column | Drag::Tab | Drag::Shelf)) || self.help.is_open());
        self.help_starts();
        self.fold_shelf(f32::from(window.viewport_size().height) / th().scale);
        self.zones.clear();
        self.slides.frame();
        self.check_cut();
        if self.carry.as_ref().is_some_and(|c| c.outside) && !cx.has_active_drag() {
            self.carry = None; // left the window again
        }
        let t = th();
        let (side_w, details_w) = self.panels(window);
        let title = self.title_bar(window, cx);
        let shelf = self.open.is_some().then(|| self.shelf_panel(window, cx));
        let side = self.sidebar(side_w, cx);
        let setup = self.setup_front();
        let center = if let Some(why) = self.homeless.clone() {
            self.homeless_view(&why, cx)
        } else if setup {
            div().size_full().flex().flex_col().child(self.tab_strip(cx)).child(self.setup_view(window, cx))
        } else if self.ue_front() {
            div().size_full().flex().flex_col().child(self.tab_strip(cx)).child(self.materials_view(window, cx))
        } else if self.open.is_none() {
            let strip = self.setup.is_some().then(|| self.tab_strip(cx));
            div().size_full().flex().flex_col().children(strip).child(div().flex_1().min_h_0().child(self.welcome(cx)))
        } else {
            let two = self.tabs.tab().panes.len() > 1;
            let first = self.pane(0, window, cx);
            let rest = two.then(|| [self.splitter(Drag::Ratio, cx).into_any_element(), self.pane(1, window, cx).into_any_element()]);
            let at = self.panes_at.clone();
            let panes = div().relative().flex_1().min_h_0().flex().when(self.tabs.tab().vertical, |d| d.flex_col()).child(first).children(rest.into_iter().flatten())
                .child(canvas(move |b, _, _| at.set(b), |_, _, _, _| {}).absolute().size_full());
            div().size_full().flex().flex_col().child(self.tab_strip(cx)).children(self.arranging.then(|| self.bars_editor(cx))).child(panes)
        };
        // Runs after both panes know what they show.
        let ask = canvas(cx.processor(|m, _: Bounds<Pixels>, w, _| {
            m.see_rooms(w);
            m.request(w)
        }), |_, _, _, _| {}).absolute().size_0();
        let wide = self.details_shown(window);
        let details = (!setup).then(|| if wide && self.ue_front() { self.material_details(details_w, window, cx).into_any_element() } else if wide { self.details(details_w, window, cx).into_any_element() } else { self.details_strip(cx).into_any_element() });
        self.help.on(Layer::Quick);
        let quick = self.quick.is_open().then(|| self.quick_panel(window, cx));
        self.help.on(Layer::Dialog);
        let over: Vec<AnyElement> = self.carry_signs().into_iter().chain(self.tab_signs()).chain(self.grab_sign())
            .chain(self.progress(window, cx).map(IntoElement::into_any_element))
            .chain(self.dialog(window, cx).map(IntoElement::into_any_element))
            .chain(self.context_menu(window, cx))
            .chain(self.picker_panel(window, cx))
            // For measurements: from the start of drawing until everything is painted.
            .chain(timed.then(|| canvas(|_, _, _| {}, move |_, _, _, _| log(|| format!("drawn in {:.2} ms", begun.elapsed().as_secs_f64() * 1e3))).absolute().size_0().into_any_element()))
            .collect();
        let gap = if wide && !setup { self.splitter(Drag::Details, cx).into_any_element() } else { div().w(s(MARGIN)).flex_none().into_any_element() };
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(rgb(t.window))
            .text_color(rgb(t.text))
            .text_size(s(t.size))
            .line_height(relative(1.4))
            .font(t.font.clone())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|m, e, w, cx| m.key(e, w, cx)))
            .capture_any_mouse_down(cx.listener(|m, _, _, cx| if m.edge.take().is_some() { cx.notify() }))
            .on_mouse_move(cx.listener(|m, e, w, cx| m.mouse_move(e, w, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|m, _, w, cx| m.mouse_up(w, cx)))
            .on_mouse_up(MouseButton::Middle, cx.listener(|m, e: &MouseUpEvent, _, cx| m.middle_up(e.position, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|m, _, w, cx| m.mouse_up(w, cx)))
            // Elements hear nothing of a pressed mouse that has left the window.
            .child(canvas(|_, _, _| {}, {
                let me = cx.entity();
                move |_, _, w, _| w.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                    if phase == DispatchPhase::Bubble && !Bounds::new(Point::default(), w.viewport_size()).contains(&e.position) {
                        me.update(cx, |m, cx| m.mouse_move(e, w, cx));
                    }
                })
            }).absolute().size_0())
            .on_modifiers_changed(cx.listener(|m, e: &ModifiersChangedEvent, _, cx| {
                if let Some(c) = m.carry.as_mut().filter(|c| !c.outside) {
                    c.keys = (e.modifiers.control, e.modifiers.shift);
                    cx.notify();
                }
            }))
            .on_drag_move(cx.listener(|m, e: &DragMoveEvent<ExternalPaths>, _, cx| {
                let paths = e.drag(cx).clone();
                m.carried_in(&paths, e.event.position, win::drag_keys(), cx)
            }))
            .on_drop(cx.listener(|m, _: &ExternalPaths, w, cx| m.let_go(w, cx)))
            .on_mouse_down(MouseButton::Navigate(NavigationDirection::Back), cx.listener(|m, _, _, cx| m.travel(true, cx)))
            .on_mouse_down(MouseButton::Navigate(NavigationDirection::Forward), cx.listener(|m, _, _, cx| m.travel(false, cx)))
            .when(matches!(self.drag, Some(Drag::Side | Drag::Details | Drag::Ratio | Drag::Width | Drag::ShelfEdge)), |d| {
                if self.drag == Some(Drag::Ratio) && self.tabs.tab().vertical { d.cursor_row_resize() } else { d.cursor_col_resize() }
            })
            // Two parts, because a gradient has only two colours.
            .children(t.gradient.iter().flat_map(|g| {
                let part = |a: u32, b: u32| div().absolute().left_0().w_full().bg(linear_gradient(180.0, linear_color_stop(rgb(a), 0.0), linear_color_stop(rgb(b), 1.0)));
                [part(g[0], g[1]).top_0().h(relative(0.55)), part(g[1], g[2]).bottom_0().h(relative(0.45))]
            }))
            .children(t.glow.iter().flat_map(|(c, k)| glow(*c, *k)))
            .child(title)
            .children(shelf)
            .child(
                div().flex_1().min_h_0().flex().p(s(MARGIN)).child(side).child(self.splitter(Drag::Side, cx))
                    .child(div().flex_1().min_w_0().h_full().rounded(s(t.r_pane)).bg(t.sheer(t.center, 0.0)).overflow_hidden().child(center))
                    .child(gap)
                    .children(details),
            )
            .child(self.status_bar())
            .child(ask)
            // Below the title bar, so that the window can still be moved.
            .children(quick.map(|q| div().absolute().top(s(TITLE_H)).left_0().right_0().bottom_0().child(q)))
            .children(over)
    }
}
