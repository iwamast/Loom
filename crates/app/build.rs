/// The icon goes into the program as number 1, where Windows, GPUI and tray.rs look for it. And what its properties tell.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/loom.ico");
    let var = |k: &str| std::env::var(k).unwrap();
    let version = var("CARGO_PKG_VERSION");
    let numbers = format!("{},{},{},0", var("CARGO_PKG_VERSION_MAJOR"), var("CARGO_PKG_VERSION_MINOR"), var("CARGO_PKG_VERSION_PATCH"));
    let icon = format!("{}/assets/loom.ico", var("CARGO_MANIFEST_DIR")).replace('\\', "/");
    let rc = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 1
{{
    BLOCK "StringFileInfo"
    {{
        BLOCK "040904B0"
        {{
            VALUE "FileDescription", "Loom"
            VALUE "ProductName", "Loom"
            VALUE "FileVersion", "{version}"
            VALUE "ProductVersion", "{version}"
            VALUE "OriginalFilename", "loom.exe"
        }}
    }}
    BLOCK "VarFileInfo"
    {{
        VALUE "Translation", 0x409, 1200
    }}
}}
"#
    );
    let path = format!("{}/loom.rc", var("OUT_DIR"));
    std::fs::write(&path, rc).unwrap();
    embed_resource::compile(path, embed_resource::NONE).manifest_optional().unwrap();
}
