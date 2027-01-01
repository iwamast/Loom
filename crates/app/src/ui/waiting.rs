//! Closing the window: Loom ends, or waits without a window until it is wanted again.
use super::dialog::{Dialog, main_button, tick_box};
use super::frame::button;
use super::panel::{joined, segment};
use super::setup::{say, way};
use super::*;
use crate::tray::{Tray, Wish, mark};
use futures::channel::oneshot;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
use windows::Win32::UI::WindowsAndMessaging::{FlashWindow, IsIconic, SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWNA, SetForegroundWindow, ShowWindow};

/// What closing the window does, as it is kept in the settings. Anything else: the user is asked.
pub(super) const HIDE: &str = "hide";
pub(super) const QUIT: &str = "quit";

/// Until what was on screen is let go of.
const CALM: Duration = Duration::from_secs(3);

#[derive(Default)]
pub(super) struct Waiting {
    tray: Option<Tray>,
    /// There is no window to see.
    on: bool,
    /// The icon is being made.
    coming: bool,
    /// To wait as soon as it is there.
    wanted: bool,
    /// What sleeps meanwhile.
    asleep: Vec<oneshot::Sender<()>>,
    _wishes: Option<Task<()>>,
}

impl Main {
    pub(super) fn is_waiting(&self) -> bool {
        self.waiting.on
    }

    /// Something to wait for, for what need not go on without a window.
    pub(super) fn sleep(&mut self) -> Option<oneshot::Receiver<()>> {
        self.is_waiting().then(|| {
            let (tx, rx) = oneshot::channel();
            self.waiting.asleep.push(tx);
            rx
        })
    }

    /// Called when the user closes the window; tells whether it may go.
    pub(super) fn closing(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // Hidden, it is not the user who closes it. And without the user's data there is nothing to wait with.
        if self.moving || self.is_waiting() || self.homeless.is_some() {
            return self.may_close(window, cx);
        }
        if self.dialogs.iter().any(|d| matches!(d, Dialog::Quit | Dialog::Close { .. })) {
            return false;
        }
        match self.set.closing.as_str() {
            HIDE => self.wait(window, cx),
            QUIT => {
                let ok = self.may_close(window, cx);
                if !ok {
                    self.lift(cx);
                }
                return ok;
            }
            _ => {
                self.show_dialog(Dialog::Close { keep: false }, window, cx);
                // Before any other question.
                self.dialogs.rotate_right(1);
                self.lift(cx);
            }
        }
        false
    }

    /// Closed from the taskbar while it was minimized, the window has a question that nobody sees.
    fn lift(&self, cx: &mut Context<Self>) {
        let h = self.hwnd;
        cx.spawn(async move |_, _| {
            let h = HWND(h as *mut _);
            unsafe {
                if IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, SW_RESTORE);
                    let _ = SetForegroundWindow(h);
                }
            }
        })
        .detach();
    }

    pub(super) fn answer_close(&mut self, quit: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Dialog::Close { keep }) = self.dialogs.front() else { return };
        if *keep {
            self.set_closing(if quit { QUIT } else { HIDE }, cx);
        }
        if !quit {
            self.close_dialog(window, cx);
            self.wait(window, cx);
        } else if self.busy() || self.packing.get() {
            // The question has said so.
            self.quit_after_cancel(window, cx);
        } else {
            self.close_dialog(window, cx);
            window.remove_window();
        }
    }

    pub(super) fn set_closing(&mut self, to: &str, cx: &mut Context<Self>) {
        self.set.closing = to.into();
        self.save_set(cx);
    }

    pub(super) fn wait(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_waiting() {
            return;
        }
        self.save_prefs();
        self.keep_opened();
        if self.waiting.tray.is_some() {
            self.vanish(window, cx);
        } else {
            self.waiting.wanted = true;
            self.show_icon(window, cx);
        }
    }

    fn icon_name(&self) -> String {
        self.open.as_ref().map_or("Loom".into(), |o| format!("{} - Loom", o.project.name))
    }

    pub(super) fn name_icon(&self) {
        if let Some(t) = &self.waiting.tray {
            t.name(&self.icon_name());
        }
    }

    #[cfg(test)]
    pub(super) fn icon_says(&self) -> Option<String> {
        self.waiting.tray.as_ref().map(|t| t.named())
    }

    /// Loom goes on without it, but then it does not wait.
    pub(super) fn show_icon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.waiting.tray.is_some() || std::mem::replace(&mut self.waiting.coming, true) {
            return;
        }
        let name = self.icon_name();
        let (tx, mut rx) = unbounded();
        // The taskbar may take its time to answer.
        let job = cx.background_executor().spawn(async move { Tray::new(&name, tx) });
        self.waiting._wishes = Some(cx.spawn_in(window, async move |this, cx| {
            let tray = job.await;
            let r = this.update_in(cx, |m, window, cx| {
                m.waiting.coming = false;
                let wanted = std::mem::take(&mut m.waiting.wanted);
                m.waiting.tray = tray;
                // Another project may have come meanwhile.
                m.name_icon();
                if m.waiting.tray.is_none() {
                    if wanted {
                        m.note = Some(words::WAIT_NO_ICON.into());
                        cx.notify();
                    }
                } else if wanted {
                    m.vanish(window, cx);
                }
                m.waiting.tray.is_some()
            });
            if !r.unwrap_or(false) {
                return;
            }
            while let Some(w) = rx.next().await {
                let r = this.update_in(cx, |m, window, cx| match w {
                    Wish::Show(folder) => {
                        m.come_back(true, cx);
                        if let Some(f) = folder.filter(|f| !m.is_open(f)) {
                            m.open_project(f, window, cx);
                        }
                    }
                    Wish::Quit => {
                        if m.may_close(window, cx) {
                            window.remove_window();
                        } else {
                            m.come_back(true, cx);
                        }
                    }
                    Wish::Lost => {
                        m.come_back(false, cx);
                        m.waiting.tray = None;
                    }
                });
                if r.is_err() {
                    break;
                }
            }
        }));
    }

    fn windows(&self, cx: &App) -> Vec<isize> {
        let pack = self.pack.and_then(|h| h.read_with(cx, |w, _| w.hwnd()).ok());
        [Some(self.hwnd), pack].into_iter().flatten().filter(|h| *h != 0).collect()
    }

    fn vanish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.waiting.on = true;
        if let Some(t) = &self.waiting.tray {
            t.answer_to(Some(&mark()));
        }
        self.close_models(cx);
        self.close_quick(cx);
        self.quick.stop();
        // They are made from their small files again.
        self.images.clear(window);
        let all = self.windows(cx);
        // Not from in here: Windows calls back at once.
        cx.spawn(async move |this, cx| {
            for h in all.iter().rev() {
                let _ = unsafe { ShowWindow(HWND(*h as *mut _), SW_HIDE) };
            }
            log(|| "waiting".into());
            cx.background_executor().timer(CALM).await;
            let _ = this.read_with(cx, |m, _| {
                if m.is_waiting() {
                    // Gives back all memory that is not touched any more.
                    let _ = unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// `front`: the user has asked for it. Or else there is a question, which waits without taking the keyboard.
    pub(super) fn come_back(&mut self, front: bool, cx: &mut Context<Self>) {
        let waited = std::mem::take(&mut self.waiting.on);
        if !waited && !front {
            return;
        }
        if let Some(t) = &self.waiting.tray {
            t.answer_to(None);
        }
        self.waiting.asleep.clear(); // wakes them
        let (mut all, home) = (self.windows(cx), self.home);
        if !waited {
            // The others are where the user has left them.
            all.truncate(1);
        }
        cx.spawn(async move |_, cx| {
            for h in &all {
                let h = HWND(*h as *mut _);
                unsafe {
                    let _ = ShowWindow(h, if IsIconic(h).as_bool() { SW_RESTORE } else if front { SW_SHOW } else { SW_SHOWNA });
                }
            }
            if front {
                let _ = home.update(cx, |_, w, _| w.activate_window());
            } else if let Some(h) = all.first() {
                let _ = unsafe { FlashWindow(HWND(*h as *mut _), true) };
            }
            log(|| "back".into());
        })
        .detach();
        cx.notify();
    }

    pub(super) fn close_body(&self, keep: bool, cx: &mut Context<Self>) -> Div {
        let t = th();
        let busy = self.busy() || self.packing.get();
        let b = |d: Stateful<Div>, id: &'static str| d.debug_selector(move || id.into()).h(s(28.0)).px(s(12.0));
        div().flex().flex_col().child(words::WAIT_ASK).child(say(words::WAIT_WHAT))
            .children(busy.then(|| div().text_color(rgb(t.warn)).child(words::WAIT_BUSY)))
            .child(way(div().id("close-keep")).debug_selector(|| "close-keep".into()).self_start().flex().items_center().gap(s(7.0)).px(s(4.0)).py(s(3.0)).rounded(s(t.r_button)).border_1().border_color(rgba(0)).cursor_pointer()
                .child(tick_box(keep)).child(words::WAIT_KEEP)
                .on_click(cx.listener(|m, _, _, cx| {
                    if let Some(Dialog::Close { keep }) = m.dialogs.front_mut() {
                        *keep = !*keep;
                    }
                    cx.notify();
                })))
            .child(div().flex().flex_wrap().justify_end().gap(s(6.0))
                .child(b(button("close-stop", words::CANCEL), "close-stop").on_click(cx.listener(|m, _, w, cx| m.close_dialog(w, cx))))
                .child(b(button("close-quit", if busy { words::WAIT_STOP_QUIT } else { words::WAIT_QUIT }), "close-quit").on_click(cx.listener(|m, _, w, cx| m.answer_close(true, w, cx))))
                .child(main_button("close-hide", words::WAIT_HIDE).debug_selector(|| "close-hide".into()).on_click(cx.listener(|m, _, w, cx| m.answer_close(false, w, cx)))))
    }

    pub(super) fn part_closing(&self, cx: &mut Context<Self>) -> Div {
        let now = match self.set.closing.as_str() {
            x @ (HIDE | QUIT) => x,
            _ => "",
        };
        let parts = [("", "closing-ask", words::WAIT_SET_ASK), (HIDE, "closing-hide", words::WAIT_HIDE), (QUIT, "closing-quit", words::WAIT_SET_QUIT)].map(|(to, id, word)| {
            let (d, on) = segment(id, word, now == to, false);
            (way(d).debug_selector(move || id.into()).on_click(cx.listener(move |m, _, _, cx| m.set_closing(to, cx))), on)
        });
        div().child(self.head_help(words::WAIT_SET, "closing-help", &words::WAIT_HELP, cx)).child(joined(parts.into()).flex_none())
    }
}
