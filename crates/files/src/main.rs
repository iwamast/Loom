//! Things that run other people's code, or read complicated files, and must not take the app down with them.
#![windows_subsystem = "windows"]
mod rar;
mod shell;
mod unpack;

fn main() {
    let a: Vec<_> = std::env::args_os().skip(1).collect();
    match a.first().and_then(|c| c.to_str()) {
        Some("unpack") if a.len() > 3 => unpack::run(a[1] == "sjis", a[2].as_ref(), &a[3..]),
        Some("menu") => shell::run(false),
        Some("menu-names") => shell::run(true),
        Some("menu-list") => shell::list(),
        Some("properties") => shell::properties(),
        _ => std::process::exit(2),
    }
}
