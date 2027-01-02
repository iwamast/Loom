//! Text in the quick look: to be read, and copied from.
use super::frame::text;
use super::*;
use loom_media::ink::Ink;
use loom_media::text::Text;
use std::sync::Arc;

const ROW: f32 = 18.0;
/// Between the numbers of the lines and the lines.
const GAP: f32 = 14.0;

/// How far it is scrolled, and what is selected: places in the whole text.
#[derive(Default)]
pub struct Reader {
    scroll: UniformListScrollHandle,
    from: usize,
    to: usize,
    dragging: bool,
}

impl Reader {
    fn range(&self) -> Range<usize> {
        self.from.min(self.to)..self.from.max(self.to)
    }

    /// What is selected, and not how far it is scrolled.
    pub fn forget(&mut self) {
        (self.from, self.to, self.dragging) = (0, 0, false);
    }
}

/// On the ground of the quick look.
fn color(i: Ink) -> u32 {
    match i {
        Ink::Word => 0xc99bd0,
        Ink::Type => 0x74bfca,
        Ink::Name => 0xe0c27c,
        Ink::Text => 0xa6c48a,
        Ink::Number => 0xe3a377,
        Ink::Note => 0x8f9c8b,
        Ink::Key => 0x8ab2e2,
    }
}

pub fn text_facts(x: &Text) -> Vec<(&'static str, String)> {
    let n = listing::thousands(x.lines() as u64);
    let n = if x.more { listing::fill(words::TEXT_LINES_MORE, &[&n]) } else { n };
    let mut v = vec![(words::TEXT_LINES, n), (words::TEXT_ENCODING, x.encoding.to_string())];
    if !x.language.is_empty() {
        v.insert(0, (words::TEXT_LANGUAGE, x.language.to_string()));
    }
    v
}

/// Room for the largest number. The digits of both fonts are 0.6 of their size wide.
fn gutter(x: &Text) -> f32 {
    (x.lines().to_string().len().max(3) as f32 * th().size_list * 0.62 + 12.0).ceil()
}

impl Main {
    /// Whether the key was for the text.
    pub(super) fn text_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(x) = self.quick.text().cloned() else { return false };
        let r = &mut self.quick.reader;
        let page = (r.scroll.0.borrow().base_handle.bounds().size.height / s(ROW)).floor().max(2.0) - 1.0;
        let m = e.keystroke.modifiers;
        match e.keystroke.key.as_str() {
            "a" if m.control => (r.from, r.to) = (0, x.all.len()),
            // With nothing selected it copies the path, as for other files.
            "c" if m.control && !r.range().is_empty() => cx.write_to_clipboard(ClipboardItem::new_string(x.all[r.range()].to_string())),
            _ if m.control => return false,
            "up" => self.text_by(-1.0),
            "down" => self.text_by(1.0),
            "pageup" => self.text_by(-page),
            "pagedown" => self.text_by(page),
            "home" => self.text_by(f32::NEG_INFINITY),
            "end" => self.text_by(f32::INFINITY),
            _ => return false,
        }
        cx.notify();
        true
    }

    /// Scrolls by so many rows, and not further than there are any.
    fn text_by(&mut self, rows: f32) {
        let Some(x) = self.quick.text() else { return };
        let h = self.quick.reader.scroll.0.borrow().base_handle.clone();
        let least = (h.bounds().size.height - s(ROW) * x.rows.len() as f32).min(px(0.0));
        let o = h.offset();
        let y = (f32::from(o.y) - rows * f32::from(s(ROW))).clamp(f32::from(least), 0.0);
        h.set_offset(point(o.x, px(y)));
    }

    /// The place in the text that is nearest to one in the window.
    fn text_at(&self, x: &Text, p: Point<Pixels>, window: &Window) -> usize {
        let t = th();
        let h = self.quick.reader.scroll.0.borrow().base_handle.clone();
        let (b, o) = (h.bounds(), h.offset());
        let row = ((p.y - b.top() - o.y) / s(ROW)).floor();
        if row < 0.0 {
            return 0;
        }
        let row = row as usize;
        if row >= x.rows.len() {
            return x.all.len();
        }
        let line = x.drawn(row);
        let run = TextRun { len: line.len(), font: t.mono.clone(), color: rgb(t.item).into(), background_color: None, underline: None, strikethrough: None };
        let line = window.text_system().shape_line(line.into(), s(t.size_list), &[run], None);
        x.from_drawn(row, line.closest_index_for_x(p.x - b.left() - o.x - s(gutter(x) + GAP)))
    }

    fn text_down(&mut self, e: &MouseDownEvent, window: &Window, cx: &mut Context<Self>) {
        let Some(x) = self.quick.text().cloned() else { return };
        let at = self.text_at(&x, e.position, window);
        let r = &mut self.quick.reader;
        (r.from, r.to) = match e.click_count {
            2 => x.word(at),
            n if n > 2 => {
                // The line and its end, also when it takes several rows.
                let from = x.all[..at].rfind('\n').map_or(0, |i| i + 1);
                (from, x.all[at..].find('\n').map_or(x.all.len(), |i| at + i + 1))
            }
            _ if e.modifiers.shift => (r.from, at),
            _ => (at, at),
        };
        r.dragging = e.click_count == 1;
        cx.notify();
    }

    fn text_drag(&mut self, e: &MouseMoveEvent, window: &Window, cx: &mut Context<Self>) {
        if !self.quick.reader.dragging {
            return;
        }
        let Some(x) = self.quick.text().cloned().filter(|_| e.pressed_button == Some(MouseButton::Left)) else {
            self.quick.reader.dragging = false;
            return;
        };
        let b = self.quick.reader.scroll.0.borrow().base_handle.bounds();
        // Outside it goes on, faster from further away.
        let out = if e.position.y < b.top() { e.position.y - b.top() } else { (e.position.y - b.bottom()).max(px(0.0)) };
        if out != px(0.0) {
            self.text_by((out / s(ROW)).clamp(-5.0, 5.0));
        }
        self.quick.reader.to = self.text_at(&x, e.position, window);
        cx.notify();
    }

    fn text_rows(&self, x: &Text, rows: Range<usize>) -> Vec<Div> {
        let t = th();
        let (wide, r) = (gutter(x), &self.quick.reader);
        // The numbers stay when the lines go sideways.
        let left = -r.scroll.0.borrow().base_handle.offset().x;
        let picked = r.range();
        rows.map(|i| {
            let row = x.rows[i];
            let lit = (picked.start < row.to && picked.end > row.from).then(|| (x.to_drawn(i, picked.start)..x.to_drawn(i, picked.end), HighlightStyle { background_color: Some(rgb(t.selected).into()), ..Default::default() }));
            let inks = x.inks_of(i).into_iter().map(|(a, c)| (a, HighlightStyle { color: Some(rgb(color(c)).into()), ..Default::default() }));
            let words = StyledText::new(x.drawn(i)).with_highlights(combine_highlights(inks, lit).filter(|h| !h.0.is_empty()).collect::<Vec<_>>());
            let number = if row.number > 0 { row.number.to_string() } else { String::new() };
            div().relative().h(s(ROW)).flex().items_center().pl(s(wide + GAP)).pr(s(24.0)).whitespace_nowrap()
                .child(div().flex_none().child(words))
                .child(div().absolute().top_0().left(left).w(s(wide)).h_full().flex().items_center().justify_end().bg(rgb(t.quick)).text_color(rgb(t.mute)).child(number))
        }).collect()
    }

    pub(super) fn text_view(&self, x: Arc<Text>, cx: &mut Context<Self>) -> Div {
        let t = th();
        let h = self.quick.reader.scroll.0.borrow().base_handle.clone();
        let me = cx.entity();
        // Also while the mouse is elsewhere.
        let mouse = canvas(|_, _, _| {}, move |_, _, window, _| {
            let it = me.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| if phase.bubble() {
                it.update(cx, |m, cx| m.text_drag(e, w, cx));
            });
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| if phase.bubble() {
                me.update(cx, |m, _| m.quick.reader.dragging = false);
            });
        });
        let more = x.more.then(|| {
            let n = listing::thousands(x.lines() as u64);
            div().flex_none().px(s(12.0)).py(s(5.0)).bg(rgb(t.band)).child(text(listing::fill(words::TEXT_MORE, &[&n])).text_size(s(t.size_small)).quiet(t.dim))
        });
        // Where one is in a long text.
        let (seen, all, off) = (f32::from(h.bounds().size.height), x.rows.len() as f32 * f32::from(s(ROW)), -f32::from(h.offset().y));
        let bar = (seen > 0.0 && all > seen).then(|| {
            let long = (seen * seen / all).max(24.0);
            div().absolute().right(px(0.0)).top(px(off / (all - seen) * (seen - long))).w(s(3.0)).h(px(long)).rounded(s(1.5)).bg(rgb(t.mute))
        });
        let (n, widest) = (x.rows.len(), x.widest);
        let rows = uniform_list("quick-text", n, cx.processor(move |m, r, _, _| m.text_rows(&x, r)))
            .with_width_from_item(Some(widest))
            .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
            .track_scroll(&self.quick.reader.scroll)
            .size_full();
        div().absolute().size_full().flex().flex_col().debug_selector(|| "quick-text".into())
            .child(
                div().flex_1().min_h_0().relative().cursor(CursorStyle::IBeam).font(t.mono.clone()).text_size(s(t.size_list)).line_height(s(ROW)).text_color(rgb(t.item))
                    .on_mouse_down(MouseButton::Left, cx.listener(|m, e: &MouseDownEvent, w, cx| {
                        m.text_down(e, w, cx);
                        cx.stop_propagation();
                    }))
                    .child(rows).children(bar).child(mouse.absolute().size_full()),
            )
            .children(more)
    }
}

#[cfg(test)]
mod tests {
    use super::{Ink, color};

    #[test]
    fn colors_are_readable() {
        for i in [Ink::Word, Ink::Type, Ink::Name, Ink::Text, Ink::Number, Ink::Note, Ink::Key] {
            assert!(crate::theme::contrast(color(i), 0x181818) >= 4.5, "{i:?}");
        }
    }
}
