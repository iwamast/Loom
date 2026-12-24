pub mod view3d;

use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::{ProcessStatus::*, SystemInformation::*, Threading::*};

/// Milliseconds since the OS created this process (includes exe/DLL loading).
pub fn ms_since_process_start() -> f64 {
    let (mut c, mut e, mut k, mut u) = <(FILETIME, FILETIME, FILETIME, FILETIME)>::default();
    let v = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
    unsafe {
        GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u).unwrap();
        (v(GetSystemTimePreciseAsFileTime()) - v(c)) as f64 / 1e4
    }
}

/// (working set MB, private bytes MB, peak working set MB)
pub fn memory_mb() -> (f64, f64, f64) {
    let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of_val(&c) as u32;
    unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut c as *mut _ as *mut _, size).unwrap() };
    let m = |b: usize| b as f64 / 1048576.0;
    (m(c.WorkingSetSize), m(c.PrivateUsage), m(c.PeakWorkingSetSize))
}

pub fn dist(v: &[f64]) -> String {
    if v.is_empty() {
        return "n=0".into();
    }
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    let q = |p: f64| v[((v.len() - 1) as f64 * p) as usize];
    format!("n={} p50={:.2} p95={:.2} p99={:.2} max={:.2}", v.len(), q(0.5), q(0.95), q(0.99), q(1.0))
}
