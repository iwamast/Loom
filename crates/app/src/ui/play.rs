//! The bar below a model that moves. The viewer keeps the time; what is asked for here goes to it with a number, and
//! what it says about an older one is not heard any more.
use super::frame::{button, choice, icon_button, text};
use super::light::column_head;
use super::model::ModelWindow;
use super::panel::{Hint, joined, keyed, lit, segment};
use super::*;
use crate::listing::{fill, thousands};
use clio_viewer::{Cmd, Event as ViewerEvent, Info, Take};

pub(super) const SPEEDS: [(f32, &str); 4] = [(0.25, "0.25×"), (0.5, "0.5×"), (1.0, "1×"), (2.0, "2×")];
/// The frames per second have no room in windows narrower than this.
const ROOM: f32 = 800.0;
/// Here one button goes through the speeds.
const SLIM: f32 = 640.0;

#[derive(Default)]
pub(super) struct Playing {
    turn: u64,
    pub on: bool,
    pub take: usize,
    pub frame: i32,
    /// The names of the animations are listed beside the model.
    pub listed: bool,
    drag: bool,
    /// Where the knob goes along.
    at: Rc<Cell<Bounds<Pixels>>>,
}

/// `450 フレーム（15 秒）`
pub(super) fn length(t: &Take, fps: f64) -> String {
    let n = t.end - t.start;
    let s = format!("{:.1}", n as f64 / fps.max(1e-3));
    format!("{} フレーム（{} 秒）", listing::thousands(n as u64), s.strip_suffix(".0").unwrap_or(&s))
}

fn rate(fps: f64) -> String {
    let s = format!("{fps:.2}");
    fill(words::FPS, &[&s.trim_end_matches('0').trim_end_matches('.')])
}

impl ModelWindow {
    /// If it moves.
    fn take(&self) -> Option<(&Take, &Info)> {
        let i = self.info.as_ref().filter(|_| self.done())?;
        Some((i.takes.get(self.playing.take)?, i))
    }

    pub(super) fn takes(&self) -> &[Take] {
        self.info.as_ref().map_or(&[], |i| &i.takes)
    }

    fn play(&mut self, on: bool, take: usize, from: Option<i32>, cx: &mut Context<Self>) {
        let p = &mut self.playing;
        p.turn += 1;
        (p.on, p.take, p.frame) = (on, take, from.unwrap_or(p.frame));
        let c = Cmd::Play { turn: p.turn, on, take, from };
        self.send(&c);
        cx.notify();
    }

    pub(super) fn play_or_stop(&mut self, cx: &mut Context<Self>) {
        if self.take().is_some() {
            self.play(!self.playing.on, self.playing.take, None, cx);
        }
    }

    /// To a frame, and no further.
    fn seek(&mut self, n: i32, cx: &mut Context<Self>) {
        let Some((a, b)) = self.take().map(|(t, _)| (t.start, t.end)) else { return };
        let n = n.clamp(a, b);
        if self.playing.on || self.playing.frame != n {
            self.play(false, self.playing.take, Some(n), cx);
        }
    }

    pub(super) fn frame_by(&mut self, by: i32, cx: &mut Context<Self>) {
        self.seek(self.playing.frame + by, cx);
    }

    pub(super) fn choose_take(&mut self, n: usize, cx: &mut Context<Self>) {
        if let Some(a) = self.takes().get(n).map(|t| t.start) {
            self.play(self.playing.on, n, Some(a), cx);
        }
    }

    /// A model has come; the same one keeps its place, about which the viewer will tell.
    pub(super) fn takes_came(&mut self, again: bool) {
        let first = self.takes().first().map_or(0, |t| t.start);
        let gone = self.playing.take >= self.takes().len();
        let p = &mut self.playing;
        if !again || gone {
            (p.on, p.take, p.frame, p.drag) = (false, 0, first, false);
        }
    }

    pub(super) fn frame_seen(&mut self, e: ViewerEvent) {
        let ViewerEvent::Frame { turn, take, frame, on, .. } = e else { return };
        let p = &mut self.playing;
        if turn == p.turn {
            (p.take, p.frame, p.on) = (take, frame, on);
        }
    }

    fn slide(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let (b, knob) = (self.playing.at.get(), 5.0 * th().scale);
        let share = ((f32::from(x - b.left()) - knob) / (f32::from(b.size.width) - 2.0 * knob).max(1.0)).clamp(0.0, 1.0);
        let Some((a, b)) = self.take().map(|(t, _)| (t.start, t.end)) else { return };
        self.seek(a + (share * (b - a) as f32).round() as i32, cx);
    }

    fn track(&self, t: &Take, cx: &mut Context<Self>) -> Stateful<Div> {
        let (c, me, on, at) = (th(), cx.entity().downgrade(), self.playing.drag, self.playing.at.clone());
        let follow = canvas(move |b, _, _| at.set(b), move |_, _, window, _| {
            if !on {
                return;
            }
            let m = me.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| if phase.bubble() {
                let _ = m.update(cx, |m, cx| {
                    if e.pressed_button == Some(MouseButton::Left) {
                        return m.slide(e.position.x, cx);
                    }
                    m.playing.drag = false; // it was let go somewhere else
                    cx.notify();
                });
            });
            let m = me.clone();
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| if phase.bubble() {
                let _ = m.update(cx, |m, cx| {
                    m.playing.drag = false;
                    cx.notify();
                });
            });
        });
        let share = |n: i32| (n - t.start) as f32 / (t.end - t.start).max(1) as f32;
        let part = (t.moves != (t.start, t.end)).then_some((share(t.moves.0), share(t.moves.1)));
        // The knob stays inside: its place is a share of what is left beside it.
        let rail = div().absolute().top_0().left_0().size_full().px(s(5.0)).child(div().relative().size_full()
            .child(div().absolute().top(s(11.0)).left_0().w_full().h(s(2.0)).rounded(s(1.0)).bg(rgb(c.raised_edge)))
            .children(part.map(|(a, b)| div().absolute().top(s(10.0)).left(relative(a)).w(relative(b - a)).min_w(px(2.0)).h(s(4.0)).rounded(s(2.0)).bg(rgb(c.dim))))
            .child(div().absolute().top(s(7.0)).left(relative(share(self.playing.frame).clamp(0.0, 1.0))).ml(s(-5.0)).size(s(10.0)).rounded(s(5.0)).bg(rgb(c.accent))));
        div().id("frames").debug_selector(|| "frames".into()).relative().flex_1().min_w(s(60.0)).h(s(24.0)).cursor_pointer().child(rail).child(follow.absolute().top_0().left_0().size_full())
            .when(part.is_some() && !on, |d| d.hint(fill(words::MOVES, &[&t.moves.0, &t.moves.1]), cx))
            .on_mouse_down(MouseButton::Left, cx.listener(|m, e: &MouseDownEvent, _, cx| {
                m.playing.drag = true;
                m.slide(e.position.x, cx);
                cx.notify();
            }))
    }

    /// Below the picture, if anything in it moves.
    pub(super) fn play_bar(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let (c, (t, info)) = (th(), self.take()?);
        let wide = f32::from(window.viewport_size().width) / c.scale;
        let row = || div().flex_none().flex().items_center().gap(s(2.0));
        let on = self.playing.on;
        let longest = t.start.to_string().len().max(t.end.to_string().len());
        let numbers = div().flex_none().w(s(longest as f32 * 14.5 + 26.0)).flex().justify_center().font(c.mono.clone()).text_size(s(c.size_small)).text_color(rgb(c.item)).child(fill(words::FRAME, &[&self.playing.frame, &t.end]));
        let mut speeds = row();
        if wide < SLIM {
            let n = SPEEDS.iter().position(|v| v.0 == self.stage.speed).unwrap_or(2);
            speeds = speeds.child(button("speed", SPEEDS[n].1).debug_selector(|| "speed".into()).w(s(46.0)).px(s(2.0)).justify_center().hint(words::SPEED, cx)
                .on_click(cx.listener(move |m, _, _, cx| m.keep(|s| s.speed = SPEEDS[(n + 1) % SPEEDS.len()].0, cx))));
        }
        if wide >= SLIM {
            speeds = speeds.child(joined(SPEEDS.into_iter().enumerate().map(|(n, (v, name))| {
                let (d, on) = segment(("speed", n), name, self.stage.speed == v, false);
                (d.debug_selector(move || format!("speed-{n}")).px(s(5.0)).hint(words::SPEED, cx).on_click(cx.listener(move |m, _, _, cx| m.keep(|s| s.speed = v, cx))), on)
            }).collect()));
        }
        let names = (info.takes.len() > 1).then(|| {
            let on = self.playing.listed && !self.helping();
            lit(button("take", ""), on).debug_selector(|| "take".into()).hint(t.name.clone(), cx).max_w(s(if wide < 1000.0 { 110.0 } else { 220.0 })).flex_shrink_1().min_w(s(40.0)).child(text(t.name.clone()).min_w_0())
                .on_click(cx.listener(|m, _, _, cx| m.list_takes(cx)))
        });
        Some(div().flex_none().h(s(36.0)).flex().items_center().gap(s(8.0)).px(s(8.0)).bg(c.sheer(c.side, 0.0)).border_t_1().border_color(rgb(c.edge)).overflow_hidden()
            .child(row()
                .child(icon_button("frame-back", "frame-back", "", false).hint(keyed(words::FRAME_BACK, ","), cx).debug_selector(|| "frame-back".into()).on_click(cx.listener(|m, _, _, cx| m.frame_by(-1, cx))))
                .child(icon_button("play", if on { "pause" } else { "play" }, "", false).hint(keyed(&[words::PLAY, words::STOP].join(words::H_AND), "Space"), cx).debug_selector(|| "play".into()).on_click(cx.listener(|m, _, _, cx| m.play_or_stop(cx))))
                .child(icon_button("frame-next", "frame-next", "", false).hint(keyed(words::FRAME_NEXT, "."), cx).debug_selector(|| "frame-next".into()).on_click(cx.listener(|m, _, _, cx| m.frame_by(1, cx)))))
            .child(icon_button("loop", "loop", "", self.stage.loops).hint(words::LOOP, cx).debug_selector(|| "loop".into()).on_click(cx.listener(|m, _, _, cx| m.keep(|s| s.loops = !s.loops, cx))))
            .child(self.track(t, cx))
            .child(numbers)
            .when(wide >= ROOM, |d| d.child(div().flex_none().text_size(s(c.size_small)).quiet(c.dim).child(rate(info.fps))))
            .child(speeds)
            .children(names))
    }

    /// The animations are to be seen beside the picture.
    pub(super) fn listing(&self) -> bool {
        self.playing.listed && self.done() && self.takes().len() > 1
    }

    /// The animations of the file, for the column beside the picture.
    pub(super) fn take_list(&self, wide: f32, cx: &mut Context<Self>) -> Option<Div> {
        let (c, all) = (th(), self.takes());
        self.listing().then(|| {
            div().flex_none().p(s(10.0)).flex().flex_col().gap(s(6.0))
                .child(column_head(words::TAKES, "takes-close", cx.listener(|m, _, _, cx| {
                    m.playing.listed = false;
                    cx.notify();
                })))
                .child(div().flex().flex_col().children(all.iter().enumerate().map(|(n, t)| {
                    self.tipped(choice(("take", n), t.name.clone(), n == self.playing.take).debug_selector(move || format!("take-{n}")), ("take", n), t.name.clone(), wide, cx)
                        .child(div().ml_auto().flex_none().text_size(s(c.size_small)).quiet(c.faint).child(fill(words::TAKE_FRAMES, &[&thousands((t.end - t.start) as u64)])))
                        .on_click(cx.listener(move |m, _, _, cx| m.choose_take(n, cx)))
                })))
        })
    }
}

#[core::prelude::v1::test]
fn lengths_and_rates() {
    let t = |start, end| Take { start, end, ..Default::default() };
    assert_eq!((length(&t(0, 450), 30.0), length(&t(101, 141), 24.0)), ("450 フレーム（15 秒）".into(), "40 フレーム（1.7 秒）".into()));
    assert_eq!([30.0, 23.976, 29.97, 60.0].map(rate), ["30 fps", "23.98 fps", "29.97 fps", "60 fps"]);
}
