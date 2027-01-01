//! Archives made here or by Windows' own tar, unpacked in folders of their own under the temp directory.
use loom_files::archive::{decode, is_archive, pack, safe, unpack};
use loom_files::*;
use std::cell::Cell;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Say(Choice, Cell<bool>);
impl Host for Say {
    fn ask(&self, _: &Clash) -> Answer {
        Answer { choice: self.0, all: false }
    }
    fn progress(&self, done: u64, total: u64, _: &str) {
        assert!(done <= total, "{done} / {total}");
        if self.1.get() && done > 0 {
            self.1.set(false);
            STOP.set(true);
        }
    }
    fn cancelled(&self) -> bool {
        STOP.get()
    }
}
thread_local!(static STOP: Cell<bool> = const { Cell::new(false) });

fn say() -> Say {
    Say(Choice::KeepBoth, Cell::new(false))
}
fn helper() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_loom-helper"))
}
fn dir() -> tempfile::TempDir {
    tempfile::Builder::new().prefix("loom-test-").tempdir().unwrap()
}
fn put(p: &Path, s: impl AsRef<[u8]>) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, s).unwrap();
}
fn get(p: &Path) -> String {
    fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}
fn names(d: &Path) -> Vec<String> {
    let mut v: Vec<_> = fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    v.sort();
    v
}
fn tar(d: &Path, args: &[&str]) {
    let o = Command::new(r"C:\Windows\System32\tar.exe").current_dir(d).args(args).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}
/// A zip with the names given as they are, byte for byte.
fn raw_zip(p: &Path, files: &[(&[u8], &[u8], u32)]) {
    let (mut out, mut dir) = (vec![], vec![]);
    for (n, data, mode) in files {
        let at = out.len() as u32;
        let mut mid = vec![];
        for x in [0u16, 0, 0, 0x5000, 0x5a21] {
            mid.extend(x.to_le_bytes());
        }
        mid.extend(crc(data).to_le_bytes());
        mid.extend((data.len() as u32).to_le_bytes());
        mid.extend((data.len() as u32).to_le_bytes());
        mid.extend((n.len() as u16).to_le_bytes());
        mid.extend([0, 0]);
        out.extend(b"PK\x03\x04\x14\0");
        out.extend(&mid[2..]);
        out.extend(*n);
        out.extend(*data);
        dir.extend(b"PK\x01\x02\x14\x03\x14\0");
        dir.extend(&mid[2..]);
        dir.extend([0; 6]);
        dir.extend((mode << 16).to_le_bytes());
        dir.extend(at.to_le_bytes());
        dir.extend(*n);
    }
    let at = out.len() as u32;
    out.extend(&dir);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((dir.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    fs::write(p, out).unwrap();
}
fn crc(b: &[u8]) -> u32 {
    !b.iter().fold(!0u32, |c, b| (0..8).fold(c ^ *b as u32, |c, _| if c & 1 == 1 { c >> 1 ^ 0xEDB88320 } else { c >> 1 }))
}
/// A RAR 5 file whose contents are stored, not packed: no free program writes packed ones.
fn raw_rar(p: &Path, files: &[(&str, &[u8])]) {
    fn v(mut n: u64) -> Vec<u8> {
        let mut o = vec![];
        loop {
            let b = (n & 127) as u8;
            n >>= 7;
            o.push(if n > 0 { b | 128 } else { b });
            if n == 0 {
                return o;
            }
        }
    }
    fn block(out: &mut Vec<u8>, body: Vec<u8>) {
        let mut h = v(body.len() as u64);
        h.extend(body);
        out.extend(crc(&h).to_le_bytes());
        out.extend(h);
    }
    let mut out = b"Rar!\x1a\x07\x01\0".to_vec();
    block(&mut out, [v(1), v(0), v(0)].concat());
    for (n, d) in files {
        let mut b = [v(2), v(2), v(d.len() as u64), v(4), v(d.len() as u64), v(0x20)].concat();
        b.extend(crc(d).to_le_bytes());
        b.extend([v(0), v(0), v(n.len() as u64)].concat());
        b.extend(n.as_bytes());
        block(&mut out, b);
        out.extend(*d);
    }
    block(&mut out, [v(5), v(0), v(0)].concat());
    fs::write(p, out).unwrap();
}

#[test]
fn zip_round_trip_with_times_and_undo() {
    let d = dir();
    let src = d.path().join("岩セット");
    put(&src.join("テクスチャ/a b.png"), "png");
    put(&src.join("n.txt"), "x".repeat(100_000));
    fs::create_dir(src.join("空")).unwrap();
    let t = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    fs::File::options().write(true).open(src.join("n.txt")).unwrap().set_modified(t).unwrap();
    let o = pack(&[src.clone()], &say());
    let z = d.path().join("岩セット.zip");
    assert_eq!(o.made, [z.clone()], "{o:?}");
    assert!(fs::metadata(&z).unwrap().len() < 5000);
    let o = pack(&[src.clone()], &say());
    assert_eq!(o.made, [d.path().join("岩セット (2).zip")]);
    // Unpacks beside the folder it came from: asked, and kept both.
    let o = unpack(&[z.clone()], false, helper(), None, &say());
    let to = d.path().join("岩セット (2)");
    assert_eq!(o.made, [to.clone()], "{o:?}");
    assert_eq!(names(&to), ["n.txt", "テクスチャ", "空"]);
    assert_eq!(get(&to.join("テクスチャ/a b.png")), "png");
    assert_eq!(fs::metadata(to.join("n.txt")).unwrap().modified().unwrap(), t);
    assert!(z.exists());
    assert_eq!(names(d.path()).len(), 4); // nothing half-finished is left
    // Windows can read it too.
    fs::create_dir(d.path().join("w")).unwrap();
    tar(d.path(), &["-xf", "岩セット.zip", "-C", "w"]);
    assert_eq!(get(&d.path().join("w/岩セット/テクスチャ/a b.png")), "png");
}

#[test]
fn shift_jis_names() {
    let d = dir();
    // "表/ソ.txt" and "ｱ.txt": second bytes that look like a backslash, and half-width kana.
    raw_zip(&d.path().join("old.zip"), &[(b"\x95\x5c/\x83\x5c.txt", b"1", 0), (b"\x95\x5c\x5c\xb1.txt", b"2", 0), (b"\x94\x5c/", b"", 0)]);
    let o = unpack(&[d.path().join("old.zip")], false, helper(), None, &say());
    assert!(o.failed.is_empty(), "{o:?}");
    assert_eq!(names(&d.path().join("old")), ["能", "表"]);
    assert_eq!(names(&d.path().join("old/表")), ["ソ.txt", "ｱ.txt"]);
    assert!(d.path().join("old/能").is_dir());
    assert_eq!(decode(&["あ.txt".into(), "b".into()]), ["あ.txt", "b"]);
}

#[test]
fn nothing_leaves_the_target() {
    for n in ["../a", "a/../../b", "/etc/x", r"\x", r"C:\x", "c:x", r"\\srv\s\x", r"a\..\..\b"] {
        assert!(safe(n).is_none(), "{n}");
    }
    assert_eq!(safe("./a//b?.txt").unwrap(), Path::new("a").join("b_.txt"));
    assert_eq!(safe("ab:c/con.txt/c. ").unwrap(), Path::new("ab_c").join("_con.txt").join("c._"));
    let d = dir();
    let sub = d.path().join("in");
    fs::create_dir(&sub).unwrap();
    raw_zip(&sub.join("evil.zip"), &[(b"ok.txt", b"1", 0), (b"../evil.txt", b"2", 0)]);
    raw_rar(&sub.join("evil.rar"), &[("ok.txt", b"1"), ("../evil.txt", b"2")]);
    raw_zip(&sub.join("link.zip"), &[(b"ok.txt", b"1", 0o100644), (b"l", b"../..", 0o120777)]);
    let o = unpack(&[sub.join("evil.zip"), sub.join("evil.rar")], false, helper(), None, &say());
    assert!(o.failed.len() == 2 && o.failed.iter().all(|f| f.why.contains("展開先の外")), "{o:?}");
    assert_eq!(names(&sub), ["evil.rar", "evil.zip", "link.zip"]);
    assert_eq!(names(d.path()), ["in"]);
    let o = unpack(&[sub.join("link.zip")], false, helper(), None, &say());
    assert!(o.failed.len() == 1 && o.failed[0].why.contains("リンク"), "{o:?}");
    assert_eq!(names(&sub.join("link")), ["ok.txt"]);
}

#[test]
fn seven_zip_and_rar_together() {
    let d = dir();
    put(&d.path().join("s/日本 語.txt"), "7");
    put(&d.path().join("s/in/big.txt"), "0123456789".repeat(500_000));
    tar(&d.path().join("s"), &["-a", "-cf", "../seven.7z", "日本 語.txt", "in"]);
    // The same archive cut in two.
    let b = fs::read(d.path().join("seven.7z")).unwrap();
    put(&d.path().join("cut.7z.001"), &b[..b.len() / 2]);
    put(&d.path().join("cut.7z.002"), &b[b.len() / 2..]);
    raw_rar(&d.path().join("r.rar"), &[("石/岩.txt", b"rar"), ("b.txt", b"")]);
    let v: Vec<_> = ["seven.7z", "r.rar", "cut.7z.001"].iter().map(|n| d.path().join(n)).collect();
    assert!(v.iter().all(|p| is_archive(p)));
    let o = unpack(&v, false, helper(), None, &say());
    assert!(o.failed.is_empty() && o.made.len() == 3, "{o:?}");
    for n in ["seven", "cut"] {
        assert_eq!(get(&d.path().join(n).join("日本 語.txt")), "7");
        assert_eq!(get(&d.path().join(n).join("in/big.txt")).len(), 5_000_000);
    }
    assert_eq!(get(&d.path().join("r/石/岩.txt")), "rar");
    assert!(d.path().join("r/b.txt").exists());
    let o = unpack(&v[1..2], true, helper(), None, &say());
    assert!(o.failed.is_empty() && d.path().join("石/岩.txt").exists() && d.path().join("b.txt").exists());
}

#[test]
fn other_zip_methods_and_passwords() {
    let d = dir();
    put(&d.path().join("s/日本.txt"), "abc".repeat(1000));
    let s = d.path().join("s");
    for m in ["lzma", "bzip2", "zstd", "xz"] {
        tar(&s, &["-a", "-cf", &format!("../{m}.zip"), "--options", &format!("zip:compression={m}"), "日本.txt"]);
        let o = unpack(&[d.path().join(format!("{m}.zip"))], false, helper(), None, &say());
        assert!(o.failed.is_empty(), "{m}: {o:?}");
        assert_eq!(get(&d.path().join(m).join("日本.txt")).len(), 3000);
    }
    for e in ["zipcrypt", "aes256"] {
        tar(&s, &["-a", "-cf", &format!("../{e}.zip"), "--options", &format!("zip:encryption={e}"), "--passphrase", "pw", "日本.txt"]);
        let o = unpack(&[d.path().join(format!("{e}.zip"))], false, helper(), None, &say());
        assert!(o.failed.len() == 1 && o.failed[0].why.contains("パスワード"), "{e}: {o:?}");
        assert!(!d.path().join(e).exists());
    }
}

#[test]
fn broken_ones_leave_nothing() {
    let d = dir();
    let noise: Vec<u8> = (0..300_000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    put(&d.path().join("s/a.bin"), &noise);
    put(&d.path().join("s/b.bin"), &noise);
    tar(&d.path().join("s"), &["-a", "-cf", "../a.7z", "a.bin", "b.bin"]);
    tar(&d.path().join("s"), &["-a", "-cf", "../a.zip", "a.bin", "b.bin"]);
    raw_rar(&d.path().join("a.rar"), &[("a.bin", &noise), ("b.bin", &noise)]);
    let mut v = vec![];
    for e in ["7z", "zip", "rar"] {
        let b = fs::read(d.path().join(format!("a.{e}"))).unwrap();
        let mut c = b.clone();
        let at = c.len() * 3 / 4;
        c[at] ^= 0x55;
        put(&d.path().join(format!("flip.{e}")), c);
        put(&d.path().join(format!("cut.{e}")), &b[..b.len() * 3 / 4]);
        put(&d.path().join(format!("text.{e}")), "not an archive");
        for k in ["flip", "cut", "text"] {
            v.push(d.path().join(format!("{k}.{e}")));
        }
    }
    let before = names(d.path());
    if let Ok(k) = std::env::var("LOOM_KEEP") {
        fs::copy(&v[6], k).unwrap();
    }
    let o = unpack(&v, false, helper(), None, &say());
    for f in &o.failed {
        println!("{} {}", f.path.file_name().unwrap().display(), f.why);
    }
    assert_eq!(o.failed.len(), 9, "{:?}", o.made);
    assert_eq!(names(d.path()), before);
}

#[test]
fn cancelling_leaves_nothing() {
    let d = dir();
    put(&d.path().join("s/a.txt"), "0123456789".repeat(1_000_000));
    tar(&d.path().join("s"), &["-a", "-cf", "../a.zip", "a.txt"]);
    let h = Say(Choice::Cancel, Cell::new(true));
    let o = unpack(&[d.path().join("a.zip")], false, helper(), None, &h);
    assert!(o.cancelled && o.steps.is_empty());
    assert_eq!(names(d.path()), ["a.zip", "s"]);
    STOP.set(false);
    let h = Say(Choice::Cancel, Cell::new(true));
    let o = pack(&[d.path().join("s")], &h);
    assert!(o.cancelled && o.steps.is_empty());
    assert_eq!(names(d.path()), ["a.zip", "s"]);
}

#[test]
fn downloaded_programs_stay_marked() {
    let d = dir();
    let z = d.path().join("d.zip");
    raw_zip(&z, &[(b"run.exe", b"x", 0), (b"a.png", b"x", 0)]);
    let mark = |p: &Path| PathBuf::from(format!("{}:Zone.Identifier", p.display()));
    fs::File::create(mark(&z)).unwrap().write_all(b"[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
    unpack(&[z], false, helper(), None, &say());
    assert!(get(&mark(&d.path().join("d/run.exe"))).contains("ZoneId=3"));
    assert!(fs::read(mark(&d.path().join("d/a.png"))).is_err());
}

/// loom-helper on real archives of the user would be: `LOOM_ARCHIVE=<copy> cargo test -- --ignored`.
#[test]
#[ignore]
fn given_archive() {
    let p = PathBuf::from(std::env::var("LOOM_ARCHIVE").unwrap());
    println!("{:#?}", unpack(&[p], false, helper(), None, &say()).failed);
}
