use gpui::*;
struct V;
impl Render for V {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(rgb(0x202020)).text_color(rgb(0xffffff)).child("Cliotheca spike")
    }
}
fn main() {
    let t0 = std::time::Instant::now();
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            cx.open_window(WindowOptions::default(), move |window, cx| {
                window.on_next_frame(move |_, _| println!("first_frame_ms={:.1}", t0.elapsed().as_secs_f64() * 1e3));
                cx.new(|_| V)
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
