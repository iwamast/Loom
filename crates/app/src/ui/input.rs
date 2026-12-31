//! One-line text field with IME support.
use gpui::*;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub struct TextInput {
    pub focus: FocusHandle,
    text: SharedString,
    pub placeholder: SharedString,
    /// Selected bytes; the caret is at `end`, or at `start` when `reversed`.
    selected: Range<usize>,
    reversed: bool,
    /// Text the IME is still composing.
    marked: Option<Range<usize>>,
    line: Option<ShapedLine>,
    bounds: Option<Bounds<Pixels>>,
    /// How far long text is scrolled to keep the caret in view.
    scroll: Pixels,
    selecting: bool,
}

/// The text changed.
pub struct Changed;
impl EventEmitter<Changed> for TextInput {}

impl TextInput {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(), text: "".into(), placeholder: "".into(), selected: 0..0, reversed: false,
            marked: None, line: None, bounds: None, scroll: px(0.0), selecting: false,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn composing(&self) -> bool {
        self.marked.is_some()
    }

    pub fn set_text(&mut self, t: &str, cx: &mut Context<Self>) {
        self.selected = 0..self.text.len();
        self.marked = None;
        self.replace(None, t, cx);
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        (self.selected, self.reversed) = (0..self.text.len(), false);
        cx.notify();
    }

    pub fn select(&mut self, r: Range<usize>, cx: &mut Context<Self>) {
        (self.selected, self.reversed) = (r, false);
        cx.notify();
    }

    fn caret(&self) -> usize {
        if self.reversed { self.selected.start } else { self.selected.end }
    }

    fn move_to(&mut self, at: usize, extend: bool, cx: &mut Context<Self>) {
        let from = match (extend, self.reversed) {
            (false, _) => at,
            (true, true) => self.selected.end,
            (true, false) => self.selected.start,
        };
        (self.selected, self.reversed) = (from.min(at)..from.max(at), at < from);
        cx.notify();
    }

    fn before(&self, at: usize) -> usize {
        self.text.grapheme_indices(true).rev().map(|g| g.0).find(|&i| i < at).unwrap_or(0)
    }

    fn after(&self, at: usize) -> usize {
        self.text.grapheme_indices(true).map(|g| g.0).find(|&i| i > at).unwrap_or(self.text.len())
    }

    /// Returns the byte range that now holds `new`.
    fn replace(&mut self, range: Option<Range<usize>>, new: &str, cx: &mut Context<Self>) -> Range<usize> {
        // A pasted path list must not bring line breaks along.
        let new = new.replace(['\r', '\n', '\t'], " ");
        let r = range.or(self.marked.take()).unwrap_or(self.selected.clone());
        let text = format!("{}{new}{}", &self.text[..r.start], &self.text[r.end..]);
        let end = r.start + new.len();
        (self.selected, self.reversed, self.marked) = (end..end, false, None);
        if text != self.text.as_ref() {
            self.text = text.into();
            cx.emit(Changed);
        }
        cx.notify();
        r.start..end
    }

    fn bytes(&self, utf16: &Range<usize>) -> Range<usize> {
        let at = |n: usize| {
            let mut seen = 0;
            self.text.char_indices().find(|(_, c)| {
                let here = seen >= n;
                seen += c.len_utf16();
                here
            }).map_or(self.text.len(), |(i, _)| i)
        };
        at(utf16.start)..at(utf16.end)
    }

    fn utf16(&self, bytes: &Range<usize>) -> Range<usize> {
        let at = |i: usize| self.text[..i].encode_utf16().count();
        at(bytes.start)..at(bytes.end)
    }

    fn index_at(&self, x: Pixels) -> usize {
        let (Some(b), Some(l)) = (&self.bounds, &self.line) else { return 0 };
        if self.text.is_empty() { 0 } else { l.closest_index_for_x(x - b.left() + self.scroll).min(self.text.len()) }
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if e.click_count >= 2 {
            return self.select_all(cx);
        }
        self.selecting = true;
        self.move_to(self.index_at(e.position.x), e.modifiers.shift, cx);
    }

    /// Characters arrive through the input handler; only editing keys are handled (and swallowed) here.
    fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let m = &e.keystroke.modifiers;
        let (all, shift) = (self.text.len(), m.shift);
        let copy = |s: &Self, cx: &mut Context<Self>| {
            if !s.selected.is_empty() {
                cx.write_to_clipboard(ClipboardItem::new_string(s.text[s.selected.clone()].to_string()));
            }
        };
        match e.keystroke.key.as_str() {
            "left" if !shift && !self.selected.is_empty() => self.move_to(self.selected.start, false, cx),
            "right" if !shift && !self.selected.is_empty() => self.move_to(self.selected.end, false, cx),
            "left" => self.move_to(self.before(self.caret()), shift, cx),
            "right" => self.move_to(self.after(self.caret()), shift, cx),
            "home" => self.move_to(0, shift, cx),
            "end" => self.move_to(all, shift, cx),
            "backspace" | "delete" => {
                if self.selected.is_empty() {
                    let at = self.caret();
                    self.selected = if e.keystroke.key == "delete" { at..self.after(at) } else { self.before(at)..at };
                }
                self.replace(None, "", cx);
            }
            "a" if m.control => self.select_all(cx),
            "c" if m.control => copy(self, cx),
            "x" if m.control => {
                copy(self, cx);
                self.replace(None, "", cx);
            }
            "v" if m.control => {
                if let Some(t) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    self.replace(None, &t, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(&mut self, r: Range<usize>, actual: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let b = self.bytes(&r);
        *actual = Some(self.utf16(&b));
        Some(self.text[b].to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.utf16(&self.selected), reversed: self.reversed })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.utf16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(&mut self, r: Option<Range<usize>>, new: &str, _: &mut Window, cx: &mut Context<Self>) {
        let r = r.map(|r| self.bytes(&r));
        self.replace(r, new, cx);
    }

    fn replace_and_mark_text_in_range(&mut self, r: Option<Range<usize>>, new: &str, select: Option<Range<usize>>, _: &mut Window, cx: &mut Context<Self>) {
        let r = r.map(|r| self.bytes(&r));
        let put = self.replace(r, new, cx);
        if let Some(s) = select {
            let base = self.utf16(&put).start;
            let b = self.bytes(&(base + s.start..base + s.end));
            self.selected = b.start.min(put.end)..b.end.min(put.end);
        }
        self.marked = (!put.is_empty()).then_some(put);
    }

    fn bounds_for_range(&mut self, r: Range<usize>, b: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let (r, l) = (self.bytes(&r), self.line.as_ref()?);
        let x = |i| b.left() + l.x_for_index(i) - self.scroll;
        Some(Bounds::from_corners(point(x(r.start), b.top()), point(x(r.end), b.bottom())))
    }

    fn character_index_for_point(&mut self, p: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let i = self.index_at(p.x);
        Some(self.utf16(&(i..i)).start)
    }
}

impl Render for TextInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .items_center()
            .overflow_hidden()
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(|m, e, w, cx| {
                cx.stop_propagation();
                m.mouse_down(e, w, cx)
            }))
            .on_mouse_move(cx.listener(|m, e: &MouseMoveEvent, _, cx| {
                if m.selecting && e.pressed_button == Some(MouseButton::Left) {
                    m.move_to(m.index_at(e.position.x), true, cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|m, _, _, _| m.selecting = false))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|m, _, _, _| m.selecting = false))
            .child(Field(cx.entity()))
    }
}

struct Field(Entity<TextInput>);

impl Element for Field {
    type RequestLayoutState = ();
    type PrepaintState = ShapedLine;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, b: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> ShapedLine {
        let style = window.text_style();
        let i = self.0.read(cx);
        let (shown, color) = if i.text.is_empty() { (i.placeholder.clone(), rgb(super::th().faint).into()) } else { (i.text.clone(), style.color) };
        let run = |len, line: bool| TextRun {
            len,
            font: style.font(),
            color,
            background_color: None,
            underline: line.then(|| UnderlineStyle { color: Some(color), thickness: px(1.0), wavy: false }),
            strikethrough: None,
        };
        let runs: Vec<_> = match &i.marked {
            Some(m) => [(m.start, false), (m.len(), true), (shown.len() - m.end, false)].into_iter().filter(|r| r.0 > 0).map(|(n, u)| run(n, u)).collect(),
            None => vec![run(shown.len(), false)],
        };
        let line = window.text_system().shape_line(shown, style.font_size.to_pixels(window.rem_size()), &runs, None);
        // All of it is selected when a name is about to be changed: that is seen from its first letter on.
        let caret = if i.text.is_empty() || i.selected == (0..i.text.len()) { px(0.0) } else { line.x_for_index(i.caret()) };
        let room = b.size.width - px(2.0);
        // Never further than to the end, or a name that would fit lacks its first letters after a longer one.
        let scroll = i.scroll.min(line.width - room).min(caret).max(caret - room).max(px(0.0));
        self.0.update(cx, |i, _| i.scroll = scroll);
        line
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, b: Bounds<Pixels>, _: &mut (), line: &mut ShapedLine, window: &mut Window, cx: &mut App) {
        let i = self.0.read(cx);
        let (focus, scroll, caret) = (i.focus.clone(), i.scroll, i.caret());
        let (selected, empty) = (i.selected.clone(), i.text.is_empty());
        window.handle_input(&focus, ElementInputHandler::new(b, self.0.clone()), cx);
        let x = |at| if empty { b.left() } else { b.left() + line.x_for_index(at) - scroll };
        let on = focus.is_focused(window);
        if on && !selected.is_empty() {
            window.paint_quad(fill(Bounds::from_corners(point(x(selected.start), b.top()), point(x(selected.end), b.bottom())), rgb(super::th().selected)));
        }
        let _ = line.paint(point(b.left() - scroll, b.top()), window.line_height(), TextAlign::Left, None, window, cx);
        if on && selected.is_empty() {
            window.paint_quad(fill(Bounds::new(point(x(caret), b.top()), size(px(1.0), b.size.height)), rgb(super::th().item)));
        }
        let line = line.clone();
        self.0.update(cx, |i, _| (i.line, i.bounds) = (Some(line), Some(b)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test; // not the one from the glob import of gpui
    use std::cell::RefCell;
    use std::rc::Rc;

    #[gpui::test]
    fn typing_and_japanese_composition(cx: &mut TestAppContext) {
        let (input, cx) = cx.add_window_view(|_, cx| TextInput::new(cx));
        let seen = Rc::new(RefCell::new(vec![]));
        let log = seen.clone();
        cx.update(|_, cx| cx.subscribe(&input, move |i, _: &Changed, cx| log.borrow_mut().push(i.read(cx).text().to_string())).detach());
        input.update_in(cx, |i, w, cx| {
            i.replace_text_in_range(None, "a😀b", w, cx);
            // The caret goes between the emoji (two UTF-16 units) and "b".
            i.move_to(i.before(i.caret()), false, cx);
            assert_eq!(i.selected_text_range(false, w, cx).unwrap().range, 3..3);
            // What the Japanese IME sends for "iwa" -> 岩.
            i.replace_and_mark_text_in_range(None, "い", Some(1..1), w, cx);
            i.replace_and_mark_text_in_range(None, "いわ", Some(2..2), w, cx);
            assert_eq!((i.text(), i.marked_text_range(w, cx), i.composing()), ("a😀いわb", Some(3..5), true));
            i.replace_and_mark_text_in_range(None, "岩", Some(0..1), w, cx);
            assert_eq!(i.selected_text_range(false, w, cx).unwrap().range, 3..4);
            i.replace_text_in_range(None, "岩", w, cx);
            assert_eq!((i.text(), i.composing(), i.caret()), ("a😀岩b", false, 8));
            // A cancelled composition leaves nothing behind.
            i.replace_and_mark_text_in_range(None, "が", None, w, cx);
            i.replace_text_in_range(None, "", w, cx);
            assert_eq!((i.text(), i.composing()), ("a😀岩b", false));
            i.move_to(i.before(i.caret()), false, cx);
            i.move_to(i.before(i.caret()), true, cx);
            i.replace_text_in_range(None, "x\r\ny", w, cx);
            assert_eq!(i.text(), "ax  y岩b");
        });
        assert_eq!(seen.borrow().last().unwrap(), "ax  y岩b");
    }

    #[gpui::test]
    fn editing_keys(cx: &mut TestAppContext) {
        let (input, cx) = cx.add_window_view(|_, cx| TextInput::new(cx));
        cx.update(|w, cx| {
            let f = input.read(cx).focus.clone();
            w.focus(&f, cx)
        });
        cx.run_until_parked();
        let text = |cx: &mut VisualTestContext| input.read_with(cx, |i, _| i.text().to_string());
        cx.simulate_input("rock wall");
        assert_eq!(text(cx), "rock wall");
        cx.simulate_keystrokes("left backspace home delete");
        assert_eq!(text(cx), "ock wal");
        cx.simulate_keystrokes("ctrl-a ctrl-x");
        assert_eq!(text(cx), "");
        cx.simulate_keystrokes("ctrl-v ctrl-v shift-left shift-left ctrl-c end ctrl-v");
        assert_eq!(text(cx), "ock walock walal");
    }
}
