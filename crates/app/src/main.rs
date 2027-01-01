#![cfg_attr(not(test), windows_subsystem = "windows")]
mod dragout;
mod engine;
mod filter;
mod icons;
mod images;
mod keys;
mod launch;
mod listing;
mod menu;
mod outside;
mod pack;
mod pictures;
mod settings;
mod shellicon;
mod software;
mod theme;
mod tray;
mod ue;
mod ui;
mod win;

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

/// A remembered place counts only while a screen still shows the title bar there. Or else in the middle, this large.
pub fn place(old: Option<clio_catalog::SavedWindow>, new: (f32, f32), cx: &App) -> WindowBounds {
    let old = old.map(|w| (Bounds::new(point(px(w.x), px(w.y)), size(px(w.width), px(w.height))), w.maximized));
    let seen = |b: &Bounds<Pixels>| {
        let bar = Bounds::new(b.origin + point(px(80.0), px(10.0)), size((b.size.width - px(260.0)).max(px(1.0)), px(20.0)));
        cx.displays().iter().any(|d| d.bounds().intersects(&bar))
    };
    match old.filter(|(b, _)| seen(b)) {
        Some((b, true)) => WindowBounds::Maximized(b),
        Some((b, false)) => WindowBounds::Windowed(b),
        None => WindowBounds::Windowed(Bounds::centered(None, size(px(new.0), px(new.1)), cx)),
    }
}

fn main() {
    log(|| "main".into());
    let arg = std::env::args_os().nth(1).map(PathBuf::from);
    if tray::hand_over(&tray::mark(), arg.as_deref()) {
        return log(|| "handed over".into());
    }
    gpui_platform::application().with_assets(icons::Icons).with_quit_mode(QuitMode::LastWindowClosed).run(move |cx: &mut App| {
        let settings = settings::Settings::load();
        theme::init(&settings.0.look, cx);
        let layout = clio_catalog::Layout::load();
        let bounds = place(layout.window, (1440.0, 900.0), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(bounds),
                window_min_size: Some(size(px(860.0), px(480.0))),
                titlebar: Some(TitlebarOptions { title: Some("Loom".into()), appears_transparent: true, ..Default::default() }),
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title("Loom");
                cx.new(|cx| ui::Main::new(arg, layout, settings, window, cx))
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
