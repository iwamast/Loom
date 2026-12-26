//! The "?" beside a title: what used to be written out below it. One is open at a time.
use super::setup::way;
use super::*;

/// The pointer rests on it this long before it opens by itself, and may leave this long on its way to the text.
const REST: Duration = Duration::from_millis(400);
const LEAVE: Duration = Duration::from_millis(200);
const WIDTH: f32 = 320.0;

/// What lies on top of what. F1 is about the topmost.
#[derive(Clone, Copy, PartialEq, PartialOrd, Default)]
pub(super) enum Layer {
    #[default]
    Page,
    Finder,
    Quick,
    Dialog,
}

#[derive(Default)]
pub(super) struct Help {
    open: Option<&'static str>,
    /// Opened by the resting pointer: goes when that leaves.
    passing: bool,
    /// The one that the pointer is on, and what happens after it has been there, or gone, for long enough.
    over: Option<&'static str>,
    wait: Option<Task<()>>,
    /// Where the open sign and its text were drawn.
    at: Rc<Cell<[Bounds<Pixels>; 2]>>,
    layer: Cell<Layer>,
    drawn: RefCell<Vec<(Layer, &'static str)>>,
}

impl Help {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn on(&self, layer: Layer) {
        self.layer.set(layer);
    }

    pub fn text_contains(&self, p: &Point<Pixels>) -> bool {
        self.is_open() && self.at.get()[1].contains(p)
    }
}

impl Main {
    /// Before anything is drawn. A text goes with the sign that it belongs to.
    pub(super) fn help_starts(&mut self) {
        let drawn = self.help.drawn.take();
        if self.help.open.is_some_and(|id| !drawn.is_empty() && !drawn.iter().any(|d| d.1 == id)) {
            self.help.open = None;
        }
        self.help.on(Layer::Page);
    }

    pub(super) fn close_help(&mut self, cx: &mut Context<Self>) {
        (self.help.wait, self.help.passing) = (None, false);
        if self.help.open.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn toggle_help(&mut self, id: &'static str, cx: &mut Context<Self>) {
        // A press keeps what was only passing.
        let open = self.help.open != Some(id) || self.help.passing;
        self.close_help(cx);
        self.help.open = open.then_some(id);
        cx.notify();
    }

    /// The next one of those that can be seen, then none.
    pub(super) fn next_help(&mut self, cx: &mut Context<Self>) {
        let v = self.help.drawn.borrow().clone();
        let Some(top) = v.iter().map(|d| d.0).reduce(|a, b| if b > a { b } else { a }) else { return };
        let ids: Vec<_> = v.iter().filter(|d| d.0 == top).map(|d| d.1).collect();
        let next = match self.help.open.and_then(|o| ids.iter().position(|i| *i == o)) {
            Some(i) => ids.get(i + 1),
            None => ids.first(),
        }.copied();
        self.close_help(cx);
        self.help.open = next;
        cx.notify();
    }

    /// Before any other meaning of a key. Whether that was all.
    pub(super) fn help_key(&mut self, e: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.command_of(e, window, cx).is_some_and(|c| c.id == "help") {
            cx.stop_propagation();
            self.next_help(cx);
            return true;
        }
        match e.keystroke.key.as_str() {
            _ if !self.help.is_open() => false,
            "escape" => {
                cx.stop_propagation();
                self.close_help(cx);
                true
            }
            // They may be meant for the sign itself.
            "enter" | "space" | "shift" | "control" | "alt" => false,
            _ => {
                self.close_help(cx);
                false
            }
        }
    }

    fn help_hover(&mut self, id: &'static str, on: bool, cx: &mut Context<Self>) {
        if on {
            self.help.over = Some(id);
        } else if self.help.over == Some(id) {
            self.help.over = None;
        }
        if self.help.is_open() && !self.help.passing {
            return;
        }
        let wait = if on { REST } else { LEAVE };
        self.help.wait = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |m, cx| {
                if m.help.is_open() && !m.help.passing || m.help.open == m.help.over {
                    return;
                }
                (m.help.open, m.help.passing) = (m.help.over, true);
                cx.notify();
            });
        }));
    }

    pub(super) fn help(&self, id: &'static str, about: &str, lines: &[&str], cx: &mut Context<Self>) -> Stateful<Div> {
        self.help_in(id, about, lines, WIDTH, false, cx)
    }

    /// `right`: the text ends where the sign does. For signs at the right end of something.
    pub(super) fn help_in(&self, id: &'static str, about: &str, lines: &[&str], width: f32, right: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = th();
        let open = self.help.open == Some(id);
        let layer = self.help.layer.get();
        self.help.drawn.borrow_mut().push((layer, id));
        let sign = div().size(s(16.0)).flex().items_center().justify_center().rounded(s(8.0)).border_1().border_color(rgb(if open { t.item } else { t.help })).text_color(rgb(if open { t.item } else { t.help }))
            .group_hover("help", |x| x.border_color(rgb(t.item)).text_color(rgb(t.item)))
            .text_size(s(t.size_small)).line_height(s(14.0)).font_weight(FontWeight::NORMAL).child("?");
        let out = div().id(id).group("help").relative().flex_none().size(s(24.0)).flex().items_center().justify_center().rounded(s(12.0)).border_1().border_color(rgba(0)).cursor_pointer()
            .role(Role::Button).aria_label(format!("{about}の説明")).aria_description(lines.join("\n")).aria_expanded(open)
            .child(sign)
            .on_mouse_down(MouseButton::Left, |_, w, cx| {
                w.prevent_default();
                cx.stop_propagation();
            })
            .on_click(cx.listener(move |m, _, _, cx| {
                cx.stop_propagation();
                m.toggle_help(id, cx)
            }))
            .on_hover(cx.listener(move |m, on, _, cx| m.help_hover(id, *on, cx)));
        // Elsewhere the Tab key goes other ways, and F1 opens it.
        let out = if layer == Layer::Page && (self.setup_front() || self.arranging) { way(out) } else { out };
        if !open {
            return out;
        }
        let (a, b) = (self.help.at.clone(), self.help.at.clone());
        let text = div().id("help-text").occlude().w(s(width)).px(s(12.0)).py(s(10.0)).flex().flex_col().gap(s(6.0)).rounded(s(6.0)).bg(rgb(t.raised)).border_1().border_color(rgb(t.popup_edge)).shadow_lg()
            .font(t.font.clone()).font_weight(FontWeight::NORMAL).text_size(s(12.0)).line_height(relative(1.7)).text_color(rgb(t.text)).text_left().whitespace_normal()
            .children(lines.iter().map(|l| div().child(l.to_string())).collect::<Vec<_>>())
            .child(canvas(move |r, _, _| b.set([b.get()[0], r]), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
            .on_hover(cx.listener(move |m, on, _, cx| if m.help.passing { m.help_hover(id, *on, cx) }))
            .on_mouse_down(MouseButton::Left, |_, w, cx| {
                w.prevent_default();
                cx.stop_propagation();
            })
            .on_mouse_down_out(cx.listener(|m, e: &MouseDownEvent, _, cx| {
                if !m.help.at.get()[0].contains(&e.position) {
                    m.close_help(cx);
                }
            }));
        let (corner, anchor) = if right { (Anchor::BottomRight, Anchor::TopRight) } else { (Anchor::BottomLeft, Anchor::TopLeft) };
        let own = Bounds::new(Point::default(), size(s(24.0), s(24.0)));
        out.child(canvas(move |r, _, _| a.set([r, a.get()[1]]), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
            .child(div().absolute().top(px(-1.0)).left(px(-1.0)).size(s(24.0)).flex().items_start().justify_start().child(
                deferred(anchored().position_mode(AnchoredPositionMode::Local).attach(own, corner).anchor(anchor).offset(point(px(0.0), s(4.0))).snap_to_window_with_margin(px(6.0)).child(text)).with_priority(3),
            ))
    }

    #[cfg(test)]
    pub(super) fn help_state(&self) -> (Option<&'static str>, Vec<&'static str>, [Bounds<Pixels>; 2]) {
        (self.help.open, self.help.drawn.borrow().iter().map(|d| d.1).collect(), self.help.at.get())
    }
}
