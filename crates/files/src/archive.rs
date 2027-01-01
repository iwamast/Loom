//! Making zip files, and unpacking zip, 7z and rar.
//! Zip is read here; the rest by the archive library inside Windows (libarchive), in a process of its own.
use crate::ops::{Host, Mode, Outcome, Run, Step, free, print, reserved, size};
use crate::win::{exists, move_file, same, wide, why, why_io};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};
use windows::Win32::Foundation::{CloseHandle, FILETIME, SYSTEMTIME};
use windows::Win32::Globalization::{MB_ERR_INVALID_CHARS, MultiByteToWideChar};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, GetDiskFreeSpaceExW, SetFileAttributesW};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime, TzSpecificLocalTimeToSystemTime};
use windows::core::PCWSTR;

/// Half-finished work lives in folders of this name; the catalog does not show them.
pub const TEMP: &str = ".cliotheca-tmp-";

pub const LOCKED: &str = "パスワードが付いているため、展開できません";
pub const OUTSIDE: &str = "展開先の外に書き込もうとする項目があるため、展開しませんでした";
pub const LINK: &str = "リンクのため、展開しませんでした";
const BROKEN: &str = "書庫が壊れているか、途中で切れています";

pub fn is_archive(p: &Path) -> bool {
    let n = name(p).to_lowercase();
    [".zip", ".7z", ".rar", ".7z.001"].iter().any(|e| n.ends_with(e))
}

fn name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

// ---- names ----

/// A path from an archive as a path below the target folder; `None` when it points elsewhere.
pub fn safe(name: &str) -> Option<PathBuf> {
    let n = name.replace('\\', "/");
    let b = n.as_bytes();
    if n.starts_with('/') || b.len() > 1 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        return None;
    }
    let mut out = PathBuf::new();
    for c in n.split('/') {
        match c {
            "" | "." => {}
            ".." => return None,
            _ => {
                let mut s: String = c.chars().map(|c| if r#"<>:"|?*"#.contains(c) || c.is_control() { '_' } else { c }).collect();
                if s.ends_with(['.', ' ']) {
                    s.pop();
                    s.push('_');
                }
                if reserved(&s) {
                    s.insert(0, '_');
                }
                out.push(s);
            }
        }
    }
    Some(out)
}

fn cp932(b: &[u8]) -> Option<String> {
    if b.is_empty() {
        return Some(String::new());
    }
    unsafe {
        let n = MultiByteToWideChar(932, MB_ERR_INVALID_CHARS, b, None);
        let mut v = vec![0u16; n as usize];
        (n > 0 && MultiByteToWideChar(932, MB_ERR_INVALID_CHARS, b, Some(&mut v)) > 0).then(|| String::from_utf16_lossy(&v))
    }
}

/// Old Japanese tools wrote names in Shift_JIS without saying so. Judged over all names together,
/// because a short one can look valid either way.
pub fn decode(names: &[Vec<u8>]) -> Vec<String> {
    if let Some(v) = names.iter().map(|b| std::str::from_utf8(b).ok().map(str::to_string)).collect() {
        return v;
    }
    let one = |b: &Vec<u8>| std::str::from_utf8(b).ok().map(str::to_string).or_else(|| cp932(b));
    names.iter().map(|b| cp932(b).or_else(|| one(b)).unwrap_or_else(|| b.iter().map(|c| if c.is_ascii() { *c as char } else { '_' }).collect())).collect()
}

// ---- times: zip stores local time ----

fn from_local(d: &zip::DateTime) -> Option<SystemTime> {
    let l = SYSTEMTIME { wYear: d.year(), wMonth: d.month() as u16, wDay: d.day() as u16, wHour: d.hour() as u16, wMinute: d.minute() as u16, wSecond: d.second() as u16, ..Default::default() };
    let (mut u, mut f) = (SYSTEMTIME::default(), FILETIME::default());
    unsafe {
        TzSpecificLocalTimeToSystemTime(None, &l, &mut u).ok()?;
        SystemTimeToFileTime(&u, &mut f).ok()?;
    }
    let t = (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_nanos(t.checked_sub(116444736000000000)? * 100))
}

fn to_local(t: SystemTime) -> Option<zip::DateTime> {
    let t = t.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_nanos() as u64 / 100 + 116444736000000000;
    let f = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    let (mut u, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        FileTimeToSystemTime(&f, &mut u).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &u, &mut l).ok()?;
    }
    zip::DateTime::from_date_and_time(l.wYear, l.wMonth as u8, l.wDay as u8, l.wHour as u8, l.wMinute as u8, l.wSecond as u8).ok()
}

// ---- a hidden folder for half-finished work ----

pub(crate) struct Temp(PathBuf);

impl Temp {
    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn new(parent: &Path) -> std::io::Result<Self> {
        static N: AtomicU32 = AtomicU32::new(0);
        let pc = format!("{TEMP}{}-", std::env::var("COMPUTERNAME").unwrap_or_default());
        // What a crash left behind here: ours, from this PC, and its process is gone.
        for e in fs::read_dir(parent)?.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            let pid = n.strip_prefix(&pc).and_then(|r| r.split('-').next()).and_then(|p| p.parse::<u32>().ok());
            if let Some(pid) = pid.filter(|p| *p != std::process::id()) {
                match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
                    Ok(h) => drop(unsafe { CloseHandle(h) }),
                    Err(_) => drop(fs::remove_dir_all(e.path())),
                }
            }
        }
        let p = parent.join(format!("{pc}{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&p)?;
        let t = Temp(p);
        let _ = unsafe { SetFileAttributesW(PCWSTR(wide(&t.0).as_ptr()), FILE_ATTRIBUTE_HIDDEN) };
        fs::create_dir(t.0.join("x"))?;
        Ok(t)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        for _ in 0..20 {
            if fs::remove_dir_all(&self.0).is_ok() || !exists(&self.0) {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

// ---- writing what comes out ----

/// Writes the contents of an archive below `dir`.
pub struct Sink {
    dir: PathBuf,
    /// Downloaded archives carry a mark; programs that come out of them keep it, so Windows still warns.
    mark: Option<Vec<u8>>,
}

impl Sink {
    pub fn new(dir: &Path, archive: &Path) -> Self {
        let mut s = archive.as_os_str().to_owned();
        s.push(":Zone.Identifier");
        Self { dir: dir.into(), mark: fs::read(s).ok() }
    }

    pub fn folder(&self, rel: &Path) -> Result<(), String> {
        fs::create_dir_all(self.dir.join(rel)).map_err(|e| why_io(&e))
    }

    pub fn file(&self, rel: &Path, time: Option<SystemTime>, fill: impl FnOnce(&mut dyn Write) -> Result<(), String>) -> Result<(), String> {
        if rel.as_os_str().is_empty() {
            return Err("名前がありません".into());
        }
        let p = free(&self.dir.join(rel));
        fs::create_dir_all(p.parent().unwrap()).map_err(|e| why_io(&e))?;
        let f = File::create_new(&p).map_err(|e| why_io(&e))?;
        let mut w = BufWriter::with_capacity(1 << 18, f);
        fill(&mut w)?;
        let f = w.into_inner().map_err(|e| why_io(e.error()))?;
        if let Some(t) = time {
            let _ = f.set_modified(t);
        }
        drop(f);
        let ext = p.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        const RUNS: [&str; 18] = ["exe", "dll", "com", "scr", "msi", "bat", "cmd", "ps1", "vbs", "js", "wsf", "hta", "lnk", "url", "reg", "jar", "docm", "xlsm"];
        if let Some(m) = self.mark.as_ref().filter(|_| RUNS.contains(&ext.as_str())) {
            let mut s = p.into_os_string();
            s.push(":Zone.Identifier");
            let _ = fs::write(s, m);
        }
        Ok(())
    }
}

// ---- unpacking ----

/// All parts of a split archive, first one first, and the name of the folder it unpacks to.
fn parts(p: &Path) -> (Vec<PathBuf>, String) {
    let n = name(p);
    let low = n.to_lowercase();
    let run = |f: &dyn Fn(usize) -> String, from: usize| -> Vec<PathBuf> { (from..).map(|i| p.with_file_name(f(i))).take_while(|p| exists(p)).collect() };
    if low.ends_with(".7z.001") {
        let base = &n[..n.len() - 3];
        return (run(&|i| format!("{base}{i:03}"), 1), n[..n.len() - 7].into());
    }
    let stem = n.rfind('.').map_or(n.as_str(), |i| &n[..i]);
    if low.ends_with(".rar") {
        if let Some(i) = stem.to_lowercase().rfind(".part") {
            let d = &stem[i + 5..];
            if !d.is_empty() && d.bytes().all(|c| c.is_ascii_digit()) {
                let (base, w) = (&stem[..i + 5], d.len());
                let v = run(&|i| format!("{base}{i:0w$}.rar"), 1);
                return (if v.is_empty() { vec![p.into()] } else { v }, stem[..i].into());
            }
        }
        let mut v = vec![p.to_path_buf()];
        v.extend(run(&|i| format!("{stem}.r{i:02}"), 0));
        return (v, stem.into());
    }
    (vec![p.into()], stem.into())
}

fn room(p: &Path) -> u64 {
    let mut n = 0;
    let _ = unsafe { GetDiskFreeSpaceExW(PCWSTR(wide(p).as_ptr()), Some(&mut n), None, None) };
    n
}

fn zip_why(e: zip::result::ZipError) -> String {
    use zip::result::ZipError::*;
    match e {
        Io(e) if e.raw_os_error().is_some() => why_io(&e),
        UnsupportedArchive(_) | CompressionMethodNotSupported(_) => "対応していない形式の zip です".into(),
        _ => BROKEN.into(),
    }
}

enum Stop {
    /// Another library may be able to; true when names are Shift_JIS.
    Method(bool),
    Why(String),
    Cancelled,
}

type Skipped = Vec<(String, String)>;

fn unzip(archive: &Path, dir: &Path, host: &dyn Host, tell: &dyn Fn(f64, &str)) -> Result<Skipped, Stop> {
    let bad = |e| Stop::Why(zip_why(e));
    let f = File::open(archive).map_err(|e| Stop::Why(why_io(&e)))?;
    let mut z = zip::ZipArchive::new(BufReader::with_capacity(1 << 16, f)).map_err(bad)?;
    let (mut raw, mut total, mut method) = (vec![], 0u64, false);
    for i in 0..z.len() {
        let e = z.by_index_raw(i).map_err(bad)?;
        if e.encrypted() {
            return Err(Stop::Why(LOCKED.into()));
        }
        raw.push(e.name_raw().to_vec());
        total = total.saturating_add(e.size());
        use zip::CompressionMethod as M;
        method |= !matches!(e.compression(), M::Stored | M::Deflated | M::Deflate64);
    }
    let names = decode(&raw);
    let paths: Option<Vec<_>> = names.iter().map(|n| safe(n)).collect();
    let paths = paths.ok_or_else(|| Stop::Why(OUTSIDE.into()))?;
    if method {
        return Err(Stop::Method(raw.iter().any(|b| std::str::from_utf8(b).is_err())));
    }
    if total > room(dir) {
        return Err(Stop::Why("ディスクの空きが足りません".into()));
    }
    let sink = Sink::new(dir, archive);
    let (mut done, mut skipped) = (0u64, vec![]);
    let mut buf = vec![0u8; 1 << 18];
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(bad)?;
        // The crate looks at the undecoded name, whose last byte can be half a character.
        let folder = names[i].ends_with(['/', '\\']);
        if e.is_symlink() {
            skipped.push((names[i].clone(), LINK.into()));
            continue;
        }
        let at = |s: String| Stop::Why(format!("{s}（{}）", names[i]));
        if folder {
            sink.folder(&paths[i]).map_err(at)?;
            continue;
        }
        let stamp = e.extra_data_fields().find_map(|x| match x {
            zip::extra_fields::ExtraField::ExtendedTimestamp(t) => t.mod_time(),
            _ => None,
        });
        let time = stamp.map(|s| SystemTime::UNIX_EPOCH + Duration::from_secs(s as u64)).or_else(|| e.last_modified().as_ref().and_then(from_local));
        let mut stop = false;
        let r = sink.file(&paths[i], time, |w| {
            loop {
                if host.cancelled() {
                    stop = true;
                    return Err(String::new());
                }
                let n = e.read(&mut buf).map_err(|e| if e.raw_os_error().is_some() { why_io(&e) } else { BROKEN.into() })?;
                if n == 0 {
                    return Ok(());
                }
                w.write_all(&buf[..n]).map_err(|e| why_io(&e))?;
                done += n as u64;
                tell(done as f64 / total.max(1) as f64, &names[i]);
            }
        });
        if stop {
            return Err(Stop::Cancelled);
        }
        r.map_err(at)?;
    }
    Ok(skipped)
}

#[derive(serde::Serialize, serde::Deserialize)]
pub enum Word {
    At { read: u64, name: String },
    Skipped { name: String, why: String },
    Failed(String),
    Done,
}

fn unpack_apart(helper: &Path, files: &[PathBuf], sjis: bool, dir: &Path, host: &dyn Host, tell: &dyn Fn(f64, &str)) -> Result<Skipped, Stop> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x08000000;
    let total: u64 = files.iter().map(|p| size(p)).sum();
    let mut child = std::process::Command::new(helper)
        .arg("unpack")
        .arg(if sjis { "sjis" } else { "auto" })
        .arg(dir)
        .args(files)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .creation_flags(NO_WINDOW)
        .spawn()
        .map_err(|_| Stop::Why("展開用のプログラム（clio-helper.exe）を起動できません".into()))?;
    let out = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for l in BufReader::new(out).lines().map_while(Result::ok) {
            if let Ok(w) = serde_json::from_str::<Word>(&l) {
                let _ = tx.send(w);
            }
        }
    });
    let mut skipped = vec![];
    let r = loop {
        if host.cancelled() {
            break Err(Stop::Cancelled);
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Word::At { read, name }) => tell(read as f64 / total.max(1) as f64, &name),
            Ok(Word::Skipped { name, why }) => skipped.push((name, why)),
            Ok(Word::Failed(e)) => break Err(Stop::Why(e)),
            Ok(Word::Done) => break Ok(skipped),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => break Err(Stop::Why("展開の途中で問題が起きました。書庫が壊れている可能性があります".into())),
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    r
}

/// Unpacks each archive into a folder of its own name beside it, or with `here` straight beside it.
/// `helper` is clio-helper.exe.
pub fn unpack(archives: &[PathBuf], here: bool, helper: &Path, root: Option<&Path>, host: &dyn Host) -> Outcome {
    let mut r = Run::new(host, root);
    // Selecting every part of a split archive means unpacking it once.
    let mut jobs: Vec<(Vec<PathBuf>, String)> = vec![];
    for a in archives {
        let j = parts(a);
        if !jobs.iter().any(|k| same(&k.0[0], &j.0[0])) {
            jobs.push(j);
        }
    }
    let sizes: Vec<u64> = jobs.iter().map(|j| j.0.iter().map(|p| size(p)).sum()).collect();
    let total = sizes.iter().sum();
    let mut before = 0;
    for ((files, stem), len) in jobs.iter().zip(&sizes) {
        if host.cancelled() {
            r.out.cancelled = true;
            break;
        }
        let a = &files[0];
        let parent = a.parent().unwrap_or(a);
        let temp = match Temp::new(parent) {
            Ok(t) => t,
            Err(e) => {
                r.fail(a, why_io(&e));
                continue;
            }
        };
        let dir = temp.0.join("x");
        let tell = |f: f64, n: &str| host.progress(before + (f.min(1.) * *len as f64) as u64, total, n);
        tell(0., &name(a));
        let is_zip = name(a).to_lowercase().ends_with(".zip");
        let got = if is_zip {
            match unzip(a, &dir, host, &tell) {
                Err(Stop::Method(sjis)) => unpack_apart(helper, files, sjis, &dir, host, &tell),
                x => x,
            }
        } else {
            unpack_apart(helper, files, false, &dir, host, &tell)
        };
        before += len;
        match got {
            Ok(skipped) => {
                for (n, w) in skipped {
                    r.fail(&a.join(n), w);
                }
                let inner: Vec<PathBuf> = fs::read_dir(&dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
                if here {
                    for p in &inner {
                        r.place(p, &parent.join(p.file_name().unwrap()), Mode::Adopt, true);
                    }
                } else {
                    let stem = safe(stem).filter(|s| !s.as_os_str().is_empty()).unwrap_or_else(|| "archive".into());
                    let to = parent.join(&stem);
                    // `rock.zip` holding only `rock\` gives `rock\`, not `rock\rock\`.
                    let from = match &inner[..] {
                        [one] if one.is_dir() && same(&parent.join(one.file_name().unwrap()), &to) => one.clone(),
                        _ => dir.clone(),
                    };
                    r.place(&from, &to, Mode::Adopt, true);
                }
            }
            Err(Stop::Why(e)) => r.fail(a, e),
            Err(Stop::Cancelled) => r.out.cancelled = true,
            Err(Stop::Method(_)) => r.fail(a, "対応していない形式の zip です"),
        }
        if r.out.cancelled {
            break;
        }
    }
    r.out
}

// ---- packing ----

/// Packs `items` into one zip beside them. A name that is taken gets a number.
pub fn pack(items: &[PathBuf], host: &dyn Host) -> Outcome {
    let mut r = Run::new(host, None);
    let Some(parent) = items.first().and_then(|p| p.parent()) else { return r.out };
    let stem = match items {
        [p] if p.is_file() => p.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
        [p] => name(p),
        _ => Some(name(parent)).filter(|n| !n.is_empty()).unwrap_or_else(|| "archive".into()),
    };
    let temp = match Temp::new(parent) {
        Ok(t) => t,
        Err(e) => {
            r.fail(parent, why_io(&e));
            return r.out;
        }
    };
    let file = temp.0.join("x.zip");
    match write_zip(items, &file, host, &mut r) {
        Ok(true) => {
            let to = free(&parent.join(format!("{stem}.zip")));
            match move_file(&file, &to) {
                Ok(()) => {
                    r.out.steps.push(Step::Created { print: print(&to), path: to.clone() });
                    r.out.made.push(to);
                }
                Err(e) => r.fail(&to, why(e)),
            }
        }
        Ok(false) => r.out.cancelled = true,
        // A zip with something missing would look complete, so there is none.
        Err((p, e)) => r.fail(&p, format!("{e}。zip は作りませんでした")),
    }
    r.out
}

fn write_zip(items: &[PathBuf], file: &Path, host: &dyn Host, r: &mut Run) -> Result<bool, (PathBuf, String)> {
    let mut all = vec![];
    let mut total = 0;
    for p in items {
        let v = print(p);
        if v.is_empty() {
            return Err((p.clone(), "見つかりません".into()));
        }
        for (rel, (dir, len, time)) in v {
            total += len;
            let full = if rel.as_os_str().is_empty() { p.clone() } else { p.join(&rel) };
            all.push((full, Path::new(&name(p)).join(rel), dir, len, time));
        }
    }
    let out = File::create_new(file).map_err(|e| (file.into(), why_io(&e)))?;
    let mut z = zip::ZipWriter::new(BufWriter::with_capacity(1 << 18, out));
    let mut buf = vec![0u8; 1 << 18];
    let mut done = 0;
    for (full, rel, dir, len, time) in all {
        let n = rel.to_string_lossy().replace('\\', "/");
        let n = n.trim_end_matches('/');
        if fs::symlink_metadata(&full).is_ok_and(|m| m.file_type().is_symlink()) {
            r.fail(&full, "リンクは zip に入れません");
            continue;
        }
        // Packed once already: trying again only costs time.
        const PACKED: [&str; 16] = ["png", "jpg", "jpeg", "webp", "zip", "7z", "rar", "gz", "mp4", "mov", "mp3", "ogg", "usdz", "spp", "sbsar", "docx"];
        let ext = full.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        let m = if PACKED.contains(&ext.as_str()) { zip::CompressionMethod::Stored } else { zip::CompressionMethod::Deflated };
        let mut o = zip::write::SimpleFileOptions::default().compression_method(m).large_file(len >= u32::MAX as u64);
        if let Some(t) = time.and_then(to_local) {
            o = o.last_modified_time(t);
        }
        let bad = |e| (full.clone(), zip_why(e));
        if dir {
            z.add_directory(n, zip::write::SimpleFileOptions::default()).map_err(bad)?;
            continue;
        }
        let io = |e: std::io::Error| (full.clone(), why_io(&e));
        let mut f = File::open(&full).map_err(io)?;
        z.start_file(n, o).map_err(bad)?;
        loop {
            if host.cancelled() {
                return Ok(false);
            }
            let k = f.read(&mut buf).map_err(io)?;
            if k == 0 {
                break;
            }
            z.write_all(&buf[..k]).map_err(io)?;
            done += k as u64;
            host.progress(done, total, n);
        }
    }
    let w = z.finish().map_err(|e| (file.into(), zip_why(e)))?;
    w.into_inner().map_err(|e| (file.into(), why_io(e.error())))?;
    Ok(true)
}
