/// The icon goes into the program as number 1, where Windows, GPUI and tray.rs look for it.
fn main() {
    println!("cargo:rerun-if-changed=assets/loom.rc");
    println!("cargo:rerun-if-changed=assets/loom.ico");
    embed_resource::compile("assets/loom.rc", embed_resource::NONE).manifest_optional().unwrap();
}
