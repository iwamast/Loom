//! Quick look: a large view of the selected file, drawn by the `clio-viewer` process into a
//! child window. GPUI cannot draw on top of that window, so all controls sit around it.
use super::frame::{button, icon_button, text};
use super::*;
use clio_viewer::{Client, Cmd, Event as ViewerEvent, Info, Opts};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The process stays warm for a while, since starting the GPU takes about half a second.
const IDLE: Duration = Duration::from_secs(60);
/// The previous picture stays up this long before the stand-in thumbnail replaces it.
const PATIENCE: Duration = Duration::from_millis(120);
const MARGIN: f32 = 28.0;

enum Load {
    Waiting,
    Done(Info),
    Failed(String),
}

struct Item {
    rel: String,
    key: u64,
    /// Request number; replies to older ones are ignored.
    seq: u64,
    load: Load,
}

#[derive(Default)]
pub struct QuickLook {
    item: Option<Item>,
    opts: Opts,
    zoom: f32,
    viewer: Option<Client>,
    _events: Option<Task<()>>,
    hwnd: isize,
    /// Where the child window was last put, in physical pixels.
    placed: Rc<Cell<[i32; 4]>>,
    seq: u64,
    generation: u64,
    opened_at: Option<std::time::Instant>,
}

impl QuickLook {
    pub fn is_open(&self) -> bool {
        self.item.is_some()
    }

    fn show(&self, on: bool) {
        if self.hwnd != 0 {
            // Asynchronous: never wait for the other process.
            let _ = unsafe { ShowWindowAsync(HWND(self.hwnd as *mut _), if on { SW_SHOWNA } else { SW_HIDE }) };
        }
    }

    fn send(&mut self, c: &Cmd) {
        if let Some(v) = &mut self.viewer {
            if let Err(e) = v.send(c) {
                log(|| format!("viewer: {e:#}")); // an Exited event follows
            }
        }
    }
}

impl Main {
    fn start_viewer(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        if self.quick.viewer.is_some() {
            return Ok(());
        }
        let exe = std::env::current_exe()?.with_file_name("clio-viewer.exe");
        let (tx, mut rx) = unbounded();
        let v = Client::spawn(&exe, self.hwnd, move |e| drop(tx.unbounded_send(e)))?;
        log(|| format!("viewer started pid={}", v.id()));
        self.quick.viewer = Some(v);
        let opts = self.quick.opts;
        self.quick.send(&Cmd::Opts(opts));
        self.quick._events = Some(cx.spawn(async move |this, cx| {
            while let Some(e) = rx.next().await {
                let r = this.update(cx, |m, cx| {
                    m.viewer_event(e);
                    cx.notify();
                });
                if r.is_err() {
                    break;
                }
            }
        }));
        Ok(())
    }

    fn viewer_event(&mut self, e: ViewerEvent) {
        let q = &mut self.quick;
        match e {
            ViewerEvent::Ready { hwnd } => {
                q.hwnd = hwnd;
                q.placed.set([0; 4]);
            }
            ViewerEvent::Loaded { seq, info } => {
                if let Some(i) = q.item.as_mut().filter(|i| i.seq == seq) {
                    let t = q.opened_at.take().map_or(0, |t| t.elapsed().as_millis());
                    log(|| format!("quick look {} in {t} ms", i.rel));
                    i.load = Load::Done(info);
                    q.show(true);
                }
            }
            ViewerEvent::Failed { seq, error, busy } => {
                if let Some(i) = q.item.as_mut().filter(|i| i.seq == seq) {
                    log(|| format!("quick look {} failed: {error}", i.rel));
                    // When the other program finishes writing, the change itself opens the file again.
                    i.load = Load::Failed(if busy { "ほかのアプリが書き込み中です".into() } else { error });
                    q.show(false);
                }
            }
            ViewerEvent::Zoom(z) => q.zoom = z,
            ViewerEvent::Exited => {
                log(|| "viewer exited".into());
                (q.viewer, q.hwnd) = (None, 0);
                if let Some(i) = &mut q.item {
                    i.load = Load::Failed("表示用プロセスが終了しました。もう一度開いてください".into());
                }
            }
        }
    }

    /// Shows the current item. `keep` leaves the camera as it is.
    pub(super) fn open_quick(&mut self, keep: bool, cx: &mut Context<Self>) {
        let Some(e) = self.tabs.cur().anchor.as_ref().and_then(|a| self.entries.get(a)).filter(|e| e.kind != Kind::Dir).cloned() else { return };
        let Some(path) = self.open.as_ref().map(|o| o.project.abs(&e.rel)) else { return };
        self.menu = Menu::None;
        self.quick.seq += 1;
        self.quick.generation += 1;
        let seq = self.quick.seq;
        self.quick.opened_at = Some(std::time::Instant::now());
        let mut load = Load::Waiting;
        if !matches!(e.kind, Kind::Image | Kind::Mesh) {
            load = Load::Failed(format!("{} の中身の表示にはまだ対応していません", e.ext().to_uppercase()));
            self.quick.show(false);
            self.quick.send(&Cmd::Close);
        } else if let Err(e) = self.start_viewer(cx) {
            load = Load::Failed(format!("表示用プロセスを起動できません: {e:#}"));
        } else {
            self.quick.send(&Cmd::Open { seq, path, keep });
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PATIENCE).await;
                let _ = this.update(cx, |m, _| {
                    if m.quick.item.as_ref().is_some_and(|i| i.seq == seq && matches!(i.load, Load::Waiting)) {
                        m.quick.show(false);
                    }
                });
            })
            .detach();
        }
        self.quick.item = Some(Item { rel: e.rel, key: e.key, seq, load });
        cx.notify();
    }

    pub(super) fn close_quick(&mut self, cx: &mut Context<Self>) {
        if self.quick.item.take().is_none() {
            return;
        }
        self.quick.show(false);
        self.quick.send(&Cmd::Close);
        self.quick.generation += 1;
        let g = self.quick.generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(IDLE).await;
            let _ = this.update(cx, |m, _| {
                if m.quick.generation == g {
                    log(|| "viewer stopped (idle)".into());
                    // Dropping the task first: this exit is not a failure.
                    (m.quick._events, m.quick.viewer, m.quick.hwnd) = (None, None, 0);
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Follows changes on disk: reloads the file when it was saved, closes when it is gone.
    pub(super) fn sync_quick(&mut self, cx: &mut Context<Self>) {
        let Some(i) = &self.quick.item else { return };
        match self.entries.get(&i.rel) {
            None => self.close_quick(cx),
            Some(e) if e.key != i.key => {
                self.tabs.cur_mut().anchor = Some(i.rel.clone());
                self.open_quick(true, cx);
            }
            _ => {}
        }
    }

    fn set_opts(&mut self, f: impl FnOnce(&mut Opts), cx: &mut Context<Self>) {
        f(&mut self.quick.opts);
        self.quick.opts.ev = self.quick.opts.ev.clamp(-10.0, 10.0);
        let o = self.quick.opts;
        self.quick.send(&Cmd::Opts(o));
        cx.notify();
    }

    fn quick_step(&mut self, by: isize, window: &Window, cx: &mut Context<Self>) {
        let before = self.tabs.cur().anchor.clone();
        self.step(by, true, window, cx);
        if self.tabs.cur().anchor != before {
            self.open_quick(false, cx);
        }
    }

    pub(super) fn quick_key(&mut self, e: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        if e.keystroke.modifiers.control {
            if e.keystroke.key == "c" {
                self.copy_paths(&self.selection(), cx);
            }
            return;
        }
        let channel = |n: u8| move |o: &mut Opts| o.channel = if o.channel == n { 0 } else { n };
        match e.keystroke.key.as_str() {
            "space" | "escape" if !e.is_held => self.close_quick(cx),
            "left" | "up" => self.quick_step(-1, window, cx),
            "right" | "down" => self.quick_step(1, window, cx),
            "r" => self.set_opts(channel(1), cx),
            "g" => self.set_opts(channel(2), cx),
            "b" => self.set_opts(channel(3), cx),
            "a" => self.set_opts(channel(4), cx),
            "t" => self.set_opts(|o| o.tiles = o.tiles % 3 + 1, cx),
            "w" => self.set_opts(|o| o.wire = !o.wire, cx),
            "[" => self.set_opts(|o| o.ev -= 0.5, cx),
            "]" => self.set_opts(|o| o.ev += 0.5, cx),
            "f" => self.quick.send(&Cmd::Fit),
            "1" => self.quick.send(&Cmd::ActualSize),
            _ => {}
        }
    }

    pub(super) fn quick_panel(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some((rel, message, info)) = self.quick.item.as_ref().map(|i| match &i.load {
            Load::Waiting => (i.rel.clone(), Some(("読み込み中…".to_string(), false)), None),
            Load::Done(info) => (i.rel.clone(), None, Some(info.clone())),
            Load::Failed(e) => (i.rel.clone(), Some((e.clone(), true)), None),
        }) else {
            return div().into_any_element();
        };
        let Some(entry) = self.entries.get(&rel).cloned() else { return div().into_any_element() };
        let failed = matches!(&message, Some((_, true)));
        // Stand-in until the viewer has drawn the real thing on top.
        let size = window.viewport_size();
        let side = (f32::from(size.width.min(size.height)) - 2.0 * MARGIN - 150.0).max(64.0);
        let picture = (!failed || entry.thumb == ThumbState::Ready).then(|| self.picture(&entry, side, window.scale_factor()));
        let (hwnd, placed) = (self.quick.hwnd, self.quick.placed.clone());
        let place = canvas(
            move |b, window, _| {
                let s = window.scale_factor();
                let at = [b.left(), b.top(), b.size.width, b.size.height].map(|v| (f32::from(v) * s).round() as i32);
                if hwnd != 0 && placed.get() != at {
                    placed.set(at);
                    let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
                    let _ = unsafe { SetWindowPos(HWND(hwnd as *mut _), None, at[0], at[1], at[2], at[3], flags) };
                }
            },
            |_, _, _, _| {},
        );
        let view = div()
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .bg(rgb(0x131313))
            .children(picture.map(|p| {
                let p = div().size(px(side)).flex_none().child(p);
                div().absolute().size_full().flex().items_center().justify_center().child(p)
            }))
            .children(message.map(|(m, bad)| {
                let label = div().px(s(12.0)).py(s(6.0)).rounded(s(4.0)).bg(rgb(th().band)).text_color(rgb(if bad { th().warn } else { th().dim })).child(m);
                div().absolute().size_full().flex().items_end().justify_center().pb(s(24.0)).child(label)
            }))
            .child(place.absolute().size_full());
        let panel = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(th().side))
            .border_1()
            .border_color(rgb(th().raised_edge))
            .rounded(s(4.0))
            .shadow_lg()
            .occlude()
            .child(self.quick_tools(&entry, cx))
            .child(view)
            .child(self.quick_facts(&entry, info));
        deferred(
            div()
                .id("quick")
                .absolute()
                .size_full()
                .top_0()
                .left_0()
                .p(s(MARGIN))
                .bg(rgba(0x000000a0))
                .occlude()
                .on_mouse_down(MouseButton::Left, cx.listener(|m, _, _, cx| m.close_quick(cx)))
                .child(panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())),
        )
        .into_any_element()
    }

    fn quick_tools(&self, e: &Entry, cx: &mut Context<Self>) -> Div {
        let o = self.quick.opts;
        let on = |b: Stateful<Div>, active: bool| b.when(active, |b| b.bg(rgb(th().selected)));
        let mut bar = div().h(s(36.0)).flex_none().flex().items_center().gap(s(6.0)).px(s(10.0)).bg(rgb(th().band));
        bar = bar.child(text(e.name().to_string()).flex_1().min_w_0().text_size(s(13.0)));
        if e.kind == Kind::Image {
            for (n, label) in ["RGB", "R", "G", "B", "A"].into_iter().enumerate() {
                let b = button(("channel", n), label).on_click(cx.listener(move |m, _, _, cx| m.set_opts(|o| o.channel = n as u8, cx)));
                bar = bar.child(on(b, o.channel == n as u8));
            }
            let ev = format!("明るさ {:+.1}", o.ev);
            bar = bar
                .child(div().w(s(10.0)))
                .child(button("darker", "−").on_click(cx.listener(|m, _, _, cx| m.set_opts(|o| o.ev -= 0.5, cx))))
                .child(on(button("ev", ev), o.ev != 0.0).on_click(cx.listener(|m, _, _, cx| m.set_opts(|o| o.ev = 0.0, cx))))
                .child(button("brighter", "＋").on_click(cx.listener(|m, _, _, cx| m.set_opts(|o| o.ev += 0.5, cx))))
                .child(div().w(s(10.0)))
                .child(on(button("tiles", format!("タイル {0}×{0}", o.tiles)), o.tiles > 1).on_click(cx.listener(|m, _, _, cx| m.set_opts(|o| o.tiles = o.tiles % 3 + 1, cx))))
                .child(button("fit", "全体").on_click(cx.listener(|m, _, _, _| m.quick.send(&Cmd::Fit))))
                .child(button("actual", "100%").on_click(cx.listener(|m, _, _, _| m.quick.send(&Cmd::ActualSize))));
        } else if e.kind == Kind::Mesh {
            bar = bar
                .child(on(button("wire", "ワイヤーフレーム"), o.wire).on_click(cx.listener(|m, _, _, cx| m.set_opts(|o| o.wire = !o.wire, cx))))
                .child(button("fit", "視点を戻す").on_click(cx.listener(|m, _, _, _| m.quick.send(&Cmd::Fit))));
        }
        bar.child(div().w(s(10.0))).child(icon_button("close-quick", "close", "閉じる（スペース）", false).on_click(cx.listener(|m, _, _, cx| m.close_quick(cx))))
    }

    fn quick_facts(&self, e: &Entry, info: Option<Info>) -> Div {
        let mut facts = vec![listing::file_size(e.size)];
        if let Some(i) = info {
            if i.width > 0 {
                facts.insert(0, format!("{} × {}", i.width, i.height));
                facts.push(format!("{} bit{} × {} ch", i.bits, if i.float { " float" } else { "" }, i.channels));
                facts.push(format!("表示 {:.0}%", self.quick.zoom * 100.0));
            } else {
                facts.push(format!("{} 三角形", listing::thousands(i.triangles)));
                facts.push(format!("{} 頂点", listing::thousands(i.vertices)));
                facts.push(format!("{} メッシュ", i.parts));
                if let Some(s) = i.size {
                    facts.push(dimensions(s, i.meters));
                }
            }
        }
        let help = match e.kind {
            Kind::Image => "ドラッグ: 移動　ホイール: 拡大　←→: 前後のファイル　スペース: 閉じる",
            Kind::Mesh => "左ドラッグ: 回転　中ドラッグ: 移動　ホイール: 拡大　←→: 前後のファイル　スペース: 閉じる",
            _ => "←→: 前後のファイル　スペース: 閉じる",
        };
        div()
            .h(s(28.0))
            .flex_none()
            .flex()
            .items_center()
            .gap(s(12.0))
            .px(s(10.0))
            .bg(rgb(th().band))
            .text_size(s(11.0))
            .child(text(facts.join("　")).flex_1().min_w_0())
            .child(div().flex_none().text_color(rgb(th().dim)).child(help))
    }
}

/// Width (X), height (Y) and depth (Z).
fn dimensions(s: [f32; 3], meters: bool) -> String {
    let largest = s.iter().copied().fold(0.0, f32::max);
    let (f, unit) = match meters {
        true if largest < 1.0 => (100.0, " cm"),
        true => (1.0, " m"),
        false => (1.0, "（単位の情報なし）"),
    };
    let n = |v: f32| {
        let v = v * f;
        if v >= 100.0 { format!("{v:.0}") } else { format!("{v:.2}") }
    };
    format!("幅 {} × 高さ {} × 奥行 {}{unit}", n(s[0]), n(s[1]), n(s[2]))
}

#[cfg(test)]
mod tests {
    use super::dimensions;

    #[test]
    fn sizes_are_readable() {
        assert_eq!(dimensions([12.5, 3.0, 0.25], true), "幅 12.50 × 高さ 3.00 × 奥行 0.25 m");
        assert_eq!(dimensions([0.5, 0.25, 0.1], true), "幅 50.00 × 高さ 25.00 × 奥行 10.00 cm");
        assert_eq!(dimensions([250.4, 1.0, 1.0], false), "幅 250 × 高さ 1.00 × 奥行 1.00（単位の情報なし）");
    }
}
