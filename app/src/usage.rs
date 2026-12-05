//! This process's memory and a disk's free space (for the sidebar and Storage).

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows_sys::Win32::System::ProcessStatus::GetProcessMemoryInfo;

/// CPU % (of the whole PC) and private memory (MB) of everything CLIPCO runs: this process, ffmpeg and
/// the window's WebView2 processes (all its children), as (cpu, (app, recorder, window)).
pub fn tree(recorder: Option<u32>) -> (f64, (u64, u64, u64)) {
    use std::collections::HashMap;
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    static PREV: parking_lot::Mutex<Option<(std::time::Instant, HashMap<u32, f64>)>> = parking_lot::Mutex::new(None);
    let me = std::process::id();
    let mut parent: HashMap<u32, u32> = HashMap::new();
    // SAFETY: `CreateToolhelp32Snapshot` takes no pointers; if valid (neither null nor
    // `INVALID_HANDLE_VALUE`), we pass a zero-initialized `PROCESSENTRY32W` with `dwSize`
    // set to its exact byte size and close `snap` exactly once before leaving the block.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if !snap.is_null() && snap as isize != -1 {
        // SAFETY: `PROCESSENTRY32W` is a plain C struct where all-zeros is a valid bit pattern.
        let mut e: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        // SAFETY: `snap` is a valid snapshot handle and `&mut e` has `dwSize` initialized.
        let mut ok = unsafe { Process32FirstW(snap, &mut e) } != 0;
        while ok {
            parent.insert(e.th32ProcessID, e.th32ParentProcessID);
            // SAFETY: `snap` is still open and `&mut e` remains a valid `PROCESSENTRY32W`.
            ok = unsafe { Process32NextW(snap, &mut e) } != 0;
        }
        // SAFETY: `snap` is an owned valid handle closed exactly once here.
        unsafe {
            CloseHandle(snap);
        }
    }
    // everything under this process
    let mut ours = vec![me];
    let mut i = 0;
    while i < ours.len() {
        let p = ours[i];
        ours.extend(parent.iter().filter(|(c, pp)| **pp == p && **c != p).map(|(c, _)| *c));
        i += 1;
    }
    let (mut parts, mut busy) = ((0u64, 0u64, 0u64), HashMap::new());
    let ft = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    let mut my_start = 0u64;
    for pid in ours {
        // only the "query" right (no memory access): Task Manager's numbers need nothing more, and CLIPCO
        // never holds a handle that could read another program's memory
        // SAFETY: `OpenProcess` takes only value arguments; null indicates failure and is checked below.
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if h.is_null() {
            continue;
        }
        let (mut a, mut b, mut k, mut u) = (
            FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            },
            FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            },
            FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            },
            FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            },
        );
        // SAFETY: `h` is a valid process handle with `PROCESS_QUERY_LIMITED_INFORMATION`,
        // and all four `FILETIME` pointers refer to valid stack variables.
        let timed = unsafe { GetProcessTimes(h, &mut a, &mut b, &mut k, &mut u) } != 0;
        if pid == me {
            my_start = ft(a);
        }
        // a child starts after its parent; an older process here only reuses a dead parent's ID: not ours
        else if !timed || ft(a) < my_start {
            // SAFETY: `h` is a valid owned handle closed once before continuing.
            unsafe {
                CloseHandle(h);
            }
            continue;
        }
        // the private working set: Task Manager's "Memory" (what the Python app showed too)
        // SAFETY: `PROCESS_MEMORY_COUNTERS_EX2` is a plain C struct where all-zeros is valid.
        let mut c: windows_sys::Win32::System::ProcessStatus::PROCESS_MEMORY_COUNTERS_EX2 =
            unsafe { std::mem::zeroed() };
        c.cb = std::mem::size_of_val(&c) as u32;
        // SAFETY: `h` is a valid process handle; `GetProcessMemoryInfo` accepts a pointer to
        // `PROCESS_MEMORY_COUNTERS_EX2` cast to `*mut PROCESS_MEMORY_COUNTERS` when `c.cb` and
        // the `cb` parameter match `size_of::<PROCESS_MEMORY_COUNTERS_EX2>()`.
        let mem_ok = unsafe { GetProcessMemoryInfo(h, &mut c as *mut _ as *mut _, c.cb) } != 0;
        // SAFETY: `h` is a valid owned handle and is not used after this single close.
        unsafe {
            CloseHandle(h);
        }
        let mb = if mem_ok {
            ((if c.PrivateWorkingSetSize > 0 {
                c.PrivateWorkingSetSize
            } else {
                c.PrivateUsage
            }) / (1024 * 1024)) as u64
        } else {
            0
        };
        if timed {
            busy.insert(pid, (ft(k) + ft(u)) as f64 / 1e7);
        }
        if pid == me {
            parts.0 += mb
        } else if Some(pid) == recorder {
            parts.1 += mb
        } else {
            parts.2 += mb
        }
    }
    let cpus = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
    let mut prev = PREV.lock();
    let cpu = match prev.as_ref() {
        Some((at, before)) if at.elapsed().as_secs_f64() > 0.05 => {
            let used: f64 = busy
                .iter()
                .map(|(p, t)| (t - before.get(p).copied().unwrap_or(*t)).max(0.0))
                .sum();
            used / at.elapsed().as_secs_f64() / cpus * 100.0
        }
        _ => 0.0,
    };
    *prev = Some((std::time::Instant::now(), busy));
    (cpu, parts)
}

/// Free bytes on the disk that holds `path` (its nearest existing folder).
pub fn free_bytes(path: &Path) -> u64 {
    let mut p = path.to_path_buf();
    while !p.exists() {
        if !p.pop() {
            break;
        }
    }
    let wide: Vec<u16> = p.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut free = 0u64;
    // SAFETY: `wide` is a NUL-terminated UTF-16 buffer that outlives the call, `&mut free` is
    // a valid writable `u64`, and the two unused output pointers are explicitly null.
    unsafe {
        GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut());
    }
    free
}
