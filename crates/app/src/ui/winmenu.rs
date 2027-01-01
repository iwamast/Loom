//! The entries of Explorer's menu inside ours. They come from other programs, so another process gets them ready:
//! our own entries are there at once, and nothing that hangs or crashes over there is felt here.
use super::*;
use futures::channel::mpsc::UnboundedSender;
use crate::menu::{STEP, WIN};
use loom_files::{MenuAsk, WinAsk, WinRow, WinSay};
use std::sync::mpsc;

/// These are in our own menu already.
const OURS: [&str; 9] = ["open", "cut", "copy", "paste", "delete", "rename", "properties", "copyaspath", "PasteLink"];

pub(super) struct WinMenu {
    id: usize,
    /// Nothing once it was given up. The process ends with it, unless it has something to do.
    tx: Option<mpsc::Sender<WinAsk>>,
    lists: HashMap<Vec<usize>, Vec<WinRow>>,
    pub failed: Option<String>,
    /// How long it may take.
    limit: Duration,
}

impl WinMenu {
    pub fn rows(&self, at: &[usize]) -> Option<&Vec<WinRow>> {
        self.lists.get(at)
    }

    /// The names from the top down to this entry.
    fn names(&self, at: &[usize]) -> Vec<String> {
        (0..at.len()).filter_map(|n| Some(self.lists.get(&at[..n])?.get(at[n])?.name.clone())).collect()
    }

    /// How it is written in the settings.
    pub fn entry(&self, at: &[usize]) -> Option<String> {
        let (last, above) = at.split_last()?;
        Some(format!("{WIN}{}|{}", self.lists.get(above)?.get(*last)?.verb.replace('|', ""), self.names(at).join(STEP)))
    }

    /// Whether an entry from the settings is offered here. Nothing while that is not known.
    pub fn offers(&self, verb: &str, names: &str) -> Option<bool> {
        let mut at = vec![];
        let names: Vec<&str> = names.split(STEP).collect();
        for (n, name) in names.iter().enumerate() {
            let rows = self.lists.get(&at)?;
            let Some(i) = rows.iter().position(|r| r.name == *name || n + 1 == names.len() && !verb.is_empty() && r.verb == verb) else { return Some(false) };
            at.push(i);
        }
        Some(true)
    }
}

/// Of the first level those that we have no command for, with single lines between them.
pub(super) fn wanted(rows: &[WinRow], top: bool) -> Vec<Option<usize>> {
    let mut v: Vec<Option<usize>> = vec![];
    for (i, r) in rows.iter().enumerate() {
        if r.line {
            if v.last().is_some_and(|l| l.is_some()) {
                v.push(None);
            }
        } else if !r.name.is_empty() && !(top && OURS.contains(&r.verb.as_str())) {
            v.push(Some(i));
        }
    }
    if v.last().is_some_and(|l| l.is_none()) {
        v.pop();
    }
    v
}

impl Main {
    /// Starts to get the entries ready for these files, or for the empty area of a folder.
    pub(super) fn call_windows(&mut self, ask: MenuAsk, cx: &mut Context<Self>) -> WinMenu {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let limit = Duration::from_secs(15) + Duration::from_millis(20) * ask.paths.len() as u32;
        let (tx, asks) = mpsc::channel();
        let (say, mut said) = unbounded();
        let since = std::time::Instant::now();
        std::thread::spawn(move || {
            if let Err(e) = serve(&ask, asks, &say, limit) {
                let _ = say.unbounded_send(WinSay::Error(e));
            }
        });
        cx.spawn(async move |this, cx| {
            while let Some(s) = said.next().await {
                let r = this.update(cx, |m, cx| {
                    log(|| format!("windows' menu said {} after {:.0} ms", match &s { WinSay::Rows(at, r) => format!("{} rows of {at:?}", r.len()), s => format!("{s:?}") }, since.elapsed().as_secs_f64() * 1e3));
                    m.windows_said(id, s, cx)
                });
                if r.is_err() {
                    break;
                }
            }
        })
        .detach();
        let mut w = WinMenu { id, tx: Some(tx), lists: HashMap::new(), failed: None, limit };
        self.open_windows(&mut w, vec![], cx);
        w
    }

    /// Asks for what lies below an entry.
    pub(super) fn open_windows(&mut self, w: &mut WinMenu, at: Vec<usize>, cx: &mut Context<Self>) {
        if w.lists.contains_key(&at) || w.tx.as_ref().is_none_or(|t| t.send(WinAsk::Open(at.clone())).is_err()) {
            return;
        }
        let (id, limit) = (w.id, w.limit);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(limit).await;
            let _ = this.update(cx, |m, cx| {
                if m.context.as_ref().and_then(|c| c.win.as_ref()).is_some_and(|w| w.id == id && !w.lists.contains_key(&at)) {
                    m.windows_said(id, WinSay::Error("応答がないため中止しました（ほかのソフトの拡張が原因の可能性があります）".into()), cx);
                }
            });
        })
        .detach();
    }

    /// Does it over there, after it is ready. The menu may be closed by then.
    pub(super) fn run_windows(&mut self, w: WinMenu, what: WinAsk, cx: &mut Context<Self>) {
        let sent = w.tx.as_ref().is_some_and(|t| t.send(what).is_ok());
        if !sent {
            self.error = Some(format!("Windows の項目を実行できません: {}", w.failed.unwrap_or_else(|| "補助プログラムが終了しています".into())));
        }
        cx.notify();
    }

    fn windows_said(&mut self, id: usize, s: WinSay, cx: &mut Context<Self>) {
        let w = self.context.as_mut().and_then(|c| c.win.as_mut()).filter(|w| w.id == id);
        match (s, w) {
            (WinSay::Rows(at, rows), Some(w)) => {
                w.lists.insert(at, rows);
            }
            (WinSay::Error(e), Some(w)) => (w.failed, w.tx) = (Some(e), None),
            (WinSay::Error(e), None) => self.error = Some(format!("Windows の項目を実行できません: {e}")),
            _ => {}
        }
        self.refresh_context();
        cx.notify();
    }
}

/// Runs until nobody asks any more. An error is told only to who still waits for something.
#[cfg(not(test))]
fn serve(ask: &MenuAsk, asks: mpsc::Receiver<WinAsk>, say: &UnboundedSender<WinSay>, limit: Duration) -> Result<(), String> {
    use std::io::{BufRead, Write};
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
    let mut c = std::process::Command::new(files::helper()).arg("menu-list").creation_flags(0x08000000).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
        .map_err(|_| "補助プログラム（loom-helper.exe）を起動できません")?;
    let mut to = c.stdin.take().unwrap();
    let out = c.stdout.take().unwrap();
    let (tell, chosen) = mpsc::channel();
    let more = say.clone();
    std::thread::spawn(move || {
        // Extensions write whatever they like here, so only marked lines count. Reading on keeps them from blocking.
        for l in std::io::BufReader::new(out).split(b'\n').map_while(Result::ok) {
            let Some(s) = std::str::from_utf8(&l).ok().and_then(|l| l.trim().strip_prefix(loom_files::REPLY)).and_then(|l| serde_json::from_str::<WinSay>(l).ok()) else { continue };
            if !matches!(s, WinSay::Rows(..)) {
                let _ = tell.send(());
            }
            let _ = more.unbounded_send(s);
        }
    });
    let mut write = |s: String| to.write_all(format!("{s}\n").as_bytes()).and_then(|()| to.flush());
    let _ = write(serde_json::to_string(ask).unwrap());
    for a in asks {
        let run = !matches!(a, WinAsk::Open(_));
        if run {
            let _ = unsafe { AllowSetForegroundWindow(c.id()) };
        }
        if write(serde_json::to_string(&a).unwrap()).is_err() {
            let _ = c.kill();
            let _ = c.wait();
            return Err("途中で落ちました（ほかのソフトの拡張が原因の可能性があります）".into());
        }
        if run {
            // What it does may take as long as it likes, but it has to begin.
            let r = chosen.recv_timeout(limit);
            if r.is_err() {
                let _ = c.kill();
            }
            let _ = c.wait();
            return match r {
                Ok(()) => Ok(()),
                Err(mpsc::RecvTimeoutError::Timeout) => Err("応答がないため中止しました（ほかのソフトの拡張が原因の可能性があります）".into()),
                Err(_) => Err("途中で落ちました（ほかのソフトの拡張が原因の可能性があります）".into()),
            };
        }
    }
    let _ = c.kill();
    let _ = c.wait();
    Ok(())
}

/// Tests must not load what is installed here.
#[cfg(test)]
fn serve(_: &MenuAsk, asks: mpsc::Receiver<WinAsk>, say: &UnboundedSender<WinSay>, _: Duration) -> Result<(), String> {
    let r = |name: &str, verb: &str| WinRow { name: name.into(), verb: verb.into(), ..Default::default() };
    let line = || WinRow { line: true, ..Default::default() };
    for a in asks {
        let s = match a {
            WinAsk::Open(at) if at.is_empty() => WinSay::Rows(at, vec![r("開く", "open"), line(), r("Git", "git_shell"), WinRow { sub: true, ..r("Sub", "") }, line(), line(), r("プロパティ", "properties")]),
            WinAsk::Open(at) => WinSay::Rows(at, vec![r("GIF", "x"), r("BMP", "x")]),
            a => WinSay::Error(format!("{a:?}")),
        };
        let _ = say.unbounded_send(s);
    }
    Ok(())
}
