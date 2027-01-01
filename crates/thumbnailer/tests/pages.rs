#![cfg(windows)]
//! Pages are drawn by another process of the same program, which only the real one can start.
use loom_thumbnailer::{Reply, Request, Tell};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

#[test]
fn a_page_without_a_saved_picture_is_drawn() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("a.ai"), include_bytes!("../../media/tests/page.ai")).unwrap();
    std::fs::write(d.path().join("b.ai"), "no pdf").unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_loom-thumbnailer")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let (mut to, mut from) = (c.stdin.take().unwrap(), BufReader::new(c.stdout.take().unwrap()));
    let mut ask = |name: &str| -> Reply {
        let r = Request { id: 1, path: d.path().join(name), out: d.path().join("out.jpg"), dress: false, cut: false };
        writeln!(to, "{}", serde_json::to_string(&Tell::Make(r)).unwrap()).unwrap();
        let mut line = String::new();
        from.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    };
    let r = ask("a.ai");
    assert_eq!((r.error, r.width), (None, None));
    let i = image::load_from_memory(&std::fs::read(d.path().join("out.jpg")).unwrap()).unwrap().into_rgb8();
    let (left, right) = (i.get_pixel(40, 64).0, i.get_pixel(200, 64).0);
    assert_eq!(i.dimensions(), (256, 128));
    assert!(left[0] > 240 && left[1] < 15 && right[1] > 240, "{left:?} {right:?}");
    assert!(ask("b.ai").error.unwrap().contains("サムネイルがありません"));
    drop(to);
    c.wait().unwrap();
}
