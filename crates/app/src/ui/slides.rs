//! Things that are put in order glide to their new places, and make room for the one that is dragged.
//!
//! Only the painting is moved: the layout is always the final one, so nothing has to wait for a movement to end and
//! the next click or drag may come at any time. Frames are asked for only while something is on its way.
use super::*;
use std::time::{Duration, Instant};

/// How long a movement takes. It is quick at first and ends gently.
pub(super) const TIME: Duration = Duration::from_millis(140);

/// How much of a way is left after `t`.
pub(super) fn left(t: Duration) -> f32 {
    let x = (t.as_secs_f32() / TIME.as_secs_f32()).min(1.0);
    (1.0 - x).powi(3)
}

struct Place {
    at: Bounds<Pixels>,
    /// Aside for the dragged one.
    shift: Point<Pixels>,
    /// Where it came from, seen from where it goes to.
    from: Point<Pixels>,
    since: Option<Instant>,
    turn: usize,
    frame: usize,
}

impl Place {
    fn rest(&self, now: Instant) -> Point<Pixels> {
        self.since.map_or(Point::default(), |s| {
            let k = left(now.saturating_duration_since(s));
            point(self.from.x * k, self.from.y * k)
        })
    }
}

#[derive(Default)]
struct State {
    /// Windows' own switch for such effects.
    on: bool,
    frame: usize,
    /// Goes up with every new order. Other reasons to be elsewhere, like scrolling, move nothing.
    turn: usize,
    places: HashMap<String, Place>,
    /// And in which drawing.
    thrown: Vec<(String, Point<Pixels>, usize)>,
}

impl State {
    fn enter(&mut self, key: &str, at: Bounds<Pixels>, since: Instant, from: Point<Pixels>) {
        let (turn, frame) = (self.turn, self.frame);
        if self.on && self.places.get(key).is_none_or(|p| p.frame + 1 < frame) {
            self.places.insert(key.into(), Place { at, shift: Point::default(), from, since: Some(since), turn, frame });
        }
    }

    /// How far from its place in the layout something is painted now, and whether it is still moving.
    fn step(&mut self, key: &str, at: Bounds<Pixels>, shift: Point<Pixels>, now: Instant) -> (Point<Pixels>, bool) {
        let (frame, turn, on) = (self.frame, self.turn, self.on);
        let thrown = self.thrown.iter().position(|t| t.0 == key).map(|i| self.thrown.remove(i).1);
        let goal = at.origin + shift;
        let old = self.places.get(key).filter(|p| p.frame + 1 >= frame);
        let from = thrown.or_else(|| {
            let p = old.filter(|p| p.shift != shift || p.turn != turn && p.at.origin != at.origin)?;
            Some(p.at.origin + p.shift + p.rest(now))
        }).filter(|_| on);
        let (from, since) = match (from, old) {
            (Some(f), _) if f == goal => (Point::default(), None),
            (Some(f), _) => (f - goal, Some(now)),
            (None, Some(p)) if on => (p.from, p.since.filter(|s| now.saturating_duration_since(*s) < TIME)),
            _ => (Point::default(), None),
        };
        let p = Place { at, shift, from, since, turn, frame };
        let d = shift + p.rest(now);
        self.places.insert(key.into(), p);
        // On whole pixels, or letters would tremble.
        (point(d.x.round(), d.y.round()), since.is_some())
    }
}

#[derive(Clone, Default)]
pub(super) struct Slides(Rc<RefCell<State>>);

impl Slides {
    /// Before each drawing of the window.
    pub fn frame(&self) {
        let x = &mut *self.0.borrow_mut();
        x.on = win::effects();
        x.frame += 1;
        // Whoever did not come for it by now is not there.
        let f = x.frame;
        x.thrown.retain(|t| t.2 + 2 >= f);
        if x.places.len() > 500 {
            let f = x.frame;
            x.places.retain(|_, p| p.frame + 2 >= f);
        }
    }

    /// The order has changed: what is elsewhere in the next drawing goes there gently.
    pub fn turn(&self) {
        self.0.borrow_mut().turn += 1;
    }

    /// Whether anything moves at all.
    pub fn on(&self) -> bool {
        self.0.borrow().on
    }

    /// The dragged one goes to its place from here.
    pub fn throw(&self, key: &str, from: Point<Pixels>) {
        let f = self.0.borrow().frame;
        self.0.borrow_mut().thrown.push((key.into(), from, f));
    }

    /// Where it is in the layout.
    pub fn place(&self, key: &str) -> Option<Bounds<Pixels>> {
        let x = self.0.borrow();
        x.places.get(key).filter(|p| p.frame + 1 >= x.frame).map(|p| p.at)
    }

    pub fn wrap(&self, key: String, shift: Point<Pixels>, child: impl IntoElement) -> Slide {
        Slide { key, shift, slides: self.clone(), child: child.into_any_element(), see: None, row: None, enter: None }
    }

    /// A layer that glides to whatever `at` tells while the window is laid out, below all that is drawn after it. At rest it
    /// ends where the row ends that it belongs to, if that can be scrolled. Without a colour it only goes along.
    pub fn under(&self, key: String, at: Target, row: Option<ScrollHandle>, color: Option<u32>, round: Pixels) -> impl IntoElement + use<> {
        let slides = self.clone();
        canvas(|_, _, _| {}, move |_, _, w, _| {
            let Some(b) = at.get() else { return };
            let (by, moving) = slides.0.borrow_mut().step(&key, b, Point::default(), Instant::now());
            if moving {
                w.request_animation_frame();
            }
            let Some(c) = color else { return };
            let corners = Corners { top_left: round, top_right: round, ..Default::default() };
            let mask = row.filter(|_| !moving).map(|r| ContentMask { bounds: r.bounds() });
            w.with_content_mask(mask, |w| w.paint_quad(fill(b + by, rgb(c)).corner_radii(corners)));
        }).absolute().size_0()
    }

    /// Where it is painted right now, if it is.
    pub fn seen(&self, key: &str) -> Option<Bounds<Pixels>> {
        let x = self.0.borrow();
        x.places.get(key).filter(|p| p.frame + 1 >= x.frame).map(|p| Bounds::new(p.at.origin + p.shift + p.rest(Instant::now()), p.at.size))
    }

    #[cfg(test)]
    pub fn drawn(&self, key: &str) -> Option<Point<Pixels>> {
        self.0.borrow().places.get(key).map(|p| p.at.origin + p.shift + p.rest(Instant::now()))
    }
}

/// Where something is in the layout, once that is known.
pub(super) type Target = Rc<Cell<Option<Bounds<Pixels>>>>;

/// Whether something in a row has another width than before.
pub(super) type Row = Rc<Cell<bool>>;

type See = Box<dyn FnOnce(Bounds<Pixels>)>;

pub(super) struct Slide {
    key: String,
    shift: Point<Pixels>,
    slides: Slides,
    child: AnyElement,
    see: Option<See>,
    row: Option<Row>,
    enter: Option<(Instant, Point<Pixels>)>,
}

impl Slide {
    /// Tells its place in the layout, wherever it is painted.
    pub fn see(mut self, f: impl FnOnce(Bounds<Pixels>) + 'static) -> Self {
        self.see = Some(Box::new(f));
        self
    }

    /// If it was not drawn until now, it comes from there, seen from its place, and is on its way since then.
    pub fn enter(mut self, from: Option<(Instant, Point<Pixels>)>) -> Self {
        self.enter = from;
        self
    }

    /// It is one of a row, in which nothing glides from where one before it, or itself, gets another width: they would be
    /// over each other on the way.
    pub fn along(mut self, row: &Row) -> Self {
        self.row = Some(row.clone());
        self
    }
}

impl Element for Slide {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, at: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
        if let Some(f) = self.see.take() {
            f(at);
        }
        if let Some(r) = &self.row {
            let mut x = self.slides.0.borrow_mut();
            r.set(r.get() || x.places.get(&self.key).is_some_and(|p| (p.at.size.width - at.size.width).abs() > px(0.5)));
            if r.get() {
                x.places.remove(&self.key);
            }
        }
        if let Some((since, from)) = self.enter {
            self.slides.0.borrow_mut().enter(&self.key, at, since, from);
        }
        let (by, moving) = self.slides.0.borrow_mut().step(&self.key, at, self.shift, Instant::now());
        if moving {
            window.request_animation_frame();
        }
        window.with_element_offset(by, |w| self.child.prepaint(w, cx));
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
        self.child.paint(window, cx);
    }
}

/// Which way the dragged one can go.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Way {
    Across,
    Down,
    Free,
}

/// What is dragged, right below the mouse.
pub(super) struct Grab {
    pub key: String,
    pub way: Way,
    /// Where it was taken, and the mouse is now.
    at: Bounds<Pixels>,
    from: Point<Pixels>,
    mouse: Point<Pixels>,
    label: String,
    /// The folder whose sign goes along.
    pic: Option<String>,
}

impl Grab {
    fn origin(&self) -> Point<Pixels> {
        let d = self.mouse - self.from;
        self.at.origin + match self.way {
            Way::Across => point(d.x, px(0.0)),
            Way::Down => point(px(0.0), d.y),
            Way::Free => d,
        }
    }
}

/// How far number `i` goes aside while number `own` is dragged to before number `to`, in steps of the dragged one's size.
pub(super) fn aside(i: usize, own: usize, to: usize) -> f32 {
    match i {
        i if i > own && i < to => -1.0,
        i if i < own && i >= to => 1.0,
        _ => 0.0,
    }
}

impl Main {
    /// Takes hold of something that is drawn with `wrap`.
    pub(super) fn grab(&mut self, key: String, way: Way, from: Point<Pixels>, mouse: Point<Pixels>, label: String, pic: Option<String>) {
        self.grab = self.slides.place(&key).map(|at| Grab { key, way, at, from, mouse, label, pic });
    }

    pub(super) fn grabbed(&self, key: &str) -> bool {
        self.grab.as_ref().is_some_and(|g| g.key == key)
    }

    /// Whether the mouse moved it.
    pub(super) fn pull(&mut self, to: Point<Pixels>) -> bool {
        self.grab.as_mut().is_some_and(|g| std::mem::replace(&mut g.mouse, to) != to)
    }

    /// Lets go: it glides to its place, wherever that is now.
    pub(super) fn release(&mut self) {
        if let Some(g) = self.grab.take() {
            self.slides.throw(&g.key, g.origin());
            if g.key == tabs::tab_key(self.tabs.tab().id) {
                self.slides.throw(tabs::FRONT, g.origin());
            }
            if let Some(p) = (0..self.parts()).find(|p| self.shown_shelf(*p).is_some_and(|t| g.key == shelf::tab_key(*p, t))) {
                self.slides.throw(&shelf::front_key(p), g.origin());
            }
        }
    }

    pub(super) fn grab_sign(&self) -> Option<AnyElement> {
        let (t, g) = (th(), self.grab.as_ref()?);
        let at = g.origin();
        Some(div().absolute().left(at.x).top(at.y).w(g.at.size.width).h(g.at.size.height).flex().items_center().gap(s(5.0)).px(s(8.0)).rounded(s(t.r_button)).bg(rgb(t.selected)).border_1().border_color(rgb(t.accent)).shadow_md().overflow_hidden()
            .text_size(s(t.size_small)).text_color(rgb(t.strong)).children(g.pic.as_ref().map(|p| self.folder_sign(p, 14.0))).child(div().min_w_0().truncate().child(g.label.clone())).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn b(x: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(0.0)), size(px(50.0), px(20.0)))
    }

    #[test]
    fn glides_only_when_the_order_changed() {
        let (mut st, t) = (State { on: true, ..Default::default() }, Instant::now());
        let at = |st: &mut State, x: f32, shift: f32, ms: u64| {
            st.frame += 1;
            let (d, moving) = st.step("a", b(x), point(px(shift), px(0.0)), t + Duration::from_millis(ms));
            (f32::from(d.x), moving)
        };
        assert_eq!(at(&mut st, 0.0, 0.0, 0), (0.0, false));
        // Scrolled, or the window became wider.
        assert_eq!(at(&mut st, 30.0, 0.0, 0), (0.0, false));
        st.turn += 1;
        assert_eq!(at(&mut st, 130.0, 0.0, 0), (-100.0, true));
        let half = at(&mut st, 130.0, 0.0, 70).0;
        assert!(half > -20.0 && half < -5.0, "{half}");
        // Another change on the way goes on from where it is.
        st.turn += 1;
        let (x, moving) = at(&mut st, 30.0, 0.0, 70);
        assert!(moving && (x - (100.0 + half)).abs() <= 1.0, "{x}");
        assert_eq!(at(&mut st, 30.0, 0.0, 70 + 140), (0.0, false));
        // Aside, and back when the thing is there by the new order: nothing moves then.
        assert_eq!(at(&mut st, 30.0, 50.0, 300), (0.0, true));
        assert_eq!(at(&mut st, 30.0, 50.0, 500), (50.0, false));
        st.turn += 1;
        assert_eq!(at(&mut st, 80.0, 0.0, 500), (0.0, false));
        // Let go somewhere else.
        st.thrown.push(("a".into(), point(px(200.0), px(7.0)), 0));
        assert_eq!(at(&mut st, 80.0, 0.0, 600), (120.0, true));
        // Not seen for a while: it just is there.
        (st.frame, st.turn) = (st.frame + 5, st.turn + 1);
        assert_eq!(at(&mut st, 500.0, 0.0, 610), (0.0, false));
        // Switched off in Windows.
        (st.on, st.turn) = (false, st.turn + 1);
        assert_eq!(at(&mut st, 0.0, 0.0, 620), (0.0, false));
        assert_eq!(at(&mut st, 0.0, 50.0, 620), (50.0, false));
    }

    #[test]
    fn room_for_the_dragged_one() {
        let v = |own, to| (0..5).map(|i| aside(i, own, to)).collect::<Vec<_>>();
        assert_eq!(v(1, 4), [0.0, 0.0, -1.0, -1.0, 0.0]);
        assert_eq!(v(3, 0), [1.0, 1.0, 1.0, 0.0, 0.0]);
        assert_eq!(v(2, 2), [0.0; 5]);
        assert_eq!(v(2, 3), [0.0; 5]);
    }
}
