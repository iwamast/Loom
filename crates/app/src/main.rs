#![cfg_attr(not(test), windows_subsystem = "windows")]
mod dragout;
mod engine;
mod filter;
mod images;
mod listing;
mod ui;

use gpui::*;
use std::io::Write;
use std::path::PathBuf;

/// Appends a timestamped line to the file named by `CLIOTHECA_LOG` (used for measurements).
pub fn log(msg: impl FnOnce() -> String) {
    static FILE: std::sync::OnceLock<Option<std::sync::Mutex<std::fs::File>>> = std::sync::OnceLock::new();
    let f = FILE.get_or_init(|| {
        let p = std::env::var_os("CLIOTHECA_LOG")?;
        std::fs::OpenOptions::new().create(true).append(true).open(p).ok().map(Into::into)
    });
    if let Some(f) = f {
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let _ = writeln!(f.lock().unwrap(), "{ms}\t{}", msg());
    }
}

fn main() {
    log(|| "main".into());
    let arg = std::env::args_os().nth(1).map(PathBuf::from);
    gpui_platform::application().with_quit_mode(QuitMode::LastWindowClosed).run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1440.0), px(860.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(760.0), px(420.0))),
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title("Cliotheca");
                cx.new(|cx| ui::Main::new(arg, window, cx))
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
