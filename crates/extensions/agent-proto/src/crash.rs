//! Windows: a crash report of this process, where macOS writes its own.
//!
//! macOS keeps a report of every program that crashes, and Studio shows the
//! one of its game (docs/apps/studio/game-view.md, "The World's loading and
//! recovery screen"). Windows keeps one only where its owner asked for it,
//! so the program writes it itself: [`write_reports`] names what is called
//! for an exception nobody handled, and that writes the exception and the
//! thread's frames to `<cache>/crashes/<program>-<pid>.json`, in the shape
//! of macOS's `.ips`: a line of JSON with the program's name, then the
//! report's. Windows goes on as it would have, and ends the process with
//! the exception for its exit code.
//!
//! A frame is a module and an offset into it, as macOS writes one with no
//! symbol. What ends a process at once (`abort`, a stack found damaged)
//! passes no filter and leaves no report.
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::json;
use windows_sys::Win32::System::Diagnostics::Debug::{
    EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS, EXCEPTION_RECORD, RtlCaptureStackBackTrace, SetUnhandledExceptionFilter,
};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW,
};

/// How many of the thread's frames are looked at.
const FRAMES: usize = 62;
/// How long the crashed thread gives the report. Whatever it holds may be
/// what the writing needs.
const TO_WRITE: Duration = Duration::from_secs(5);

static REPORT: OnceLock<(&'static str, PathBuf)> = OnceLock::new();

/// Where the reports are. The cache's tidying removes old ones.
pub fn dir() -> PathBuf {
    crate::cache_dir().join("crashes")
}

/// From here on a crash of this process, `program`, leaves a report in `dir`.
pub fn write_reports(program: &'static str, dir: PathBuf) {
    if REPORT.set((program, dir)).is_ok() {
        // SAFETY: the filter is a function of this program, there until it ends.
        unsafe { SetUnhandledExceptionFilter(Some(filter)) };
    }
}

unsafe extern "system" fn filter(exception: *const EXCEPTION_POINTERS) -> i32 {
    static ONCE: AtomicBool = AtomicBool::new(false);
    if ONCE.swap(true, Ordering::SeqCst) {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    // SAFETY: Windows gives a valid record for as long as this call takes.
    let record = unsafe { *(*exception).ExceptionRecord };
    let (frames, count) = frames();
    let at = record.ExceptionAddress as usize;
    let why = why(&record);
    // On a thread of its own: this one may have run out of stack.
    let (done, written) = std::sync::mpsc::channel();
    let writer = std::thread::Builder::new().spawn(move || {
        if let Some((program, dir)) = REPORT.get() {
            let text = report(program, &why, from_the_fault(&frames[..count], at));
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(dir.join(format!("{program}-{}.json", std::process::id())), text);
        }
        let _ = done.send(());
    });
    if writer.is_ok() {
        let _ = written.recv_timeout(TO_WRITE);
    }
    EXCEPTION_CONTINUE_SEARCH
}

/// This thread's return addresses, innermost first: the filter's own, those
/// of Windows' dispatch, the instruction that faulted, and its callers.
fn frames() -> ([usize; FRAMES], usize) {
    let mut found = [0usize; FRAMES];
    // SAFETY: room for as many addresses as are asked for.
    let n = unsafe { RtlCaptureStackBackTrace(0, FRAMES as u32, found.as_mut_ptr().cast::<*mut c_void>(), std::ptr::null_mut()) };
    (found, usize::from(n))
}

/// The frames from the faulting instruction `at` outwards; only that one
/// when the walk did not get to it.
fn from_the_fault(frames: &[usize], at: usize) -> Vec<usize> {
    match frames.iter().position(|f| *f == at) {
        Some(i) => frames[i..].to_vec(),
        None => vec![at],
    }
}

/// The exception by its code, and for an access where to.
fn why(record: &EXCEPTION_RECORD) -> String {
    let code = record.ExceptionCode as u32;
    let to = record.ExceptionInformation[1];
    let how = match record.ExceptionInformation[0] {
        0 => "reading",
        1 => "writing",
        _ => "running",
    };
    if code == 0xc000_0005 && record.NumberParameters >= 2 {
        format!("{code:#010x}, {how} {to:#x}")
    } else {
        format!("{code:#010x}")
    }
}

fn report(program: &str, why: &str, frames: Vec<usize>) -> String {
    let mut images: Vec<(usize, String)> = Vec::new();
    let frames: Vec<_> = frames
        .into_iter()
        .map(|at| {
            let (base, name) = module(at);
            let index = images.iter().position(|(b, _)| *b == base).unwrap_or_else(|| {
                images.push((base, name));
                images.len() - 1
            });
            json!({"imageIndex": index, "imageOffset": at - base})
        })
        .collect();
    let head = json!({"app_name": program});
    let body = json!({
        "pid": std::process::id(),
        "procName": program,
        "exception": {"type": why},
        "usedImages": images.iter().map(|(base, name)| json!({"base": base, "name": name})).collect::<Vec<_>>(),
        "threads": [{"triggered": true, "frames": frames}],
    });
    format!("{head}\n{body:#}\n")
}

/// The module `at` is in, by its base and file name; code no file holds has
/// the base 0, so its offset is the address.
fn module(at: usize) -> (usize, String) {
    let mut handle = std::ptr::null_mut();
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    // SAFETY: with FROM_ADDRESS the name is an address to look up, not a string.
    let found = unsafe { GetModuleHandleExW(flags, at as *const u16, &mut handle) };
    if found == 0 {
        return (0, "code of no file".into());
    }
    let mut name = [0u16; 1024];
    // SAFETY: the buffer and its length.
    let n = unsafe { GetModuleFileNameW(handle, name.as_mut_ptr(), name.len() as u32) } as usize;
    let path = String::from_utf16_lossy(&name[..n.min(name.len())]);
    let file = Path::new(&path).file_name().map(|f| f.to_string_lossy().into_owned());
    (handle as usize, file.unwrap_or(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIR: &str = "H2_TEST_CRASH_DIR";

    /// The child half of the test below: it reads an address nothing is at.
    #[test]
    fn a_child_that_crashes() {
        if let Some(dir) = std::env::var_os(DIR) {
            write_reports("h2", dir.into());
            let nowhere = std::hint::black_box(16usize) as *const u8;
            // SAFETY: none: the fault is the test.
            let read = unsafe { nowhere.read_volatile() };
            println!("{read}");
        }
    }

    #[test]
    fn a_crash_leaves_a_report_with_the_frames_from_the_fault() {
        let dir = std::env::temp_dir().join(format!("agent-proto-crash-{}", std::process::id()));
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "crash::tests::a_child_that_crashes", "--nocapture"])
            .env(DIR, &dir)
            .spawn()
            .unwrap();
        let status = child.wait().unwrap();
        assert_eq!(status.code().map(|c| c as u32), Some(0xc000_0005), "Windows still ends it with the exception");
        let text = std::fs::read_to_string(dir.join(format!("h2-{}.json", child.id()))).unwrap();
        let (head, body) = text.split_once('\n').unwrap();
        let head: serde_json::Value = serde_json::from_str(head).unwrap();
        let body: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(head["app_name"], "h2");
        assert_eq!(body["pid"], child.id());
        assert_eq!(body["exception"]["type"], "0xc0000005, reading 0x10");
        let frames = body["threads"][0]["frames"].as_array().unwrap();
        assert!(frames.len() > 2, "the fault and its callers: {text}");
        let own = std::env::current_exe().unwrap();
        let first = frames[0]["imageIndex"].as_u64().unwrap() as usize;
        assert_eq!(body["usedImages"][first]["name"], own.file_name().unwrap().to_str().unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_report_starts_at_the_fault() {
        assert_eq!(from_the_fault(&[1, 2, 30, 4], 30), [30, 4]);
        assert_eq!(from_the_fault(&[1, 2], 30), [30], "the walk stopped before it");
    }
}
