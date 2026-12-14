//! The game process as `vr.stream.status` reports it: CPU of the whole
//! process and of each thread, and resident memory. A call reports the
//! CPU used since the call before it, so the first call has none.
//!
//! macOS only, through the Mach calls the system libraries export
//! (declared here, as the crate has no `libc`); elsewhere every figure is
//! absent.
use std::sync::Mutex;

/// One reading of the process.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sample {
    /// Percent of one core since the previous reading.
    pub cpu_percent: Option<f32>,
    pub resident_bytes: Option<u64>,
    /// Each thread name's percent of one core since the previous reading;
    /// threads of one name are summed.
    pub threads: Vec<(String, f32)>,
}

struct Previous {
    at: timeline::host_clock::Instant,
    process_s: f64,
    threads: Vec<(String, f64)>,
}

static PREVIOUS: Mutex<Option<Previous>> = Mutex::new(None);

/// The process now.
pub fn sample() -> Sample {
    let Some(now) = read() else {
        return Sample::default();
    };
    let at = timeline::host_clock::Instant::now();
    let mut previous = PREVIOUS.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = Sample { resident_bytes: now.resident_bytes, ..Default::default() };
    if let Some(prev) = previous.as_ref() {
        let wall = at.duration_since(prev.at).as_secs_f64();
        if wall >= 0.05 {
            out.cpu_percent = Some(super::percent_of_core(now.process_s - prev.process_s, wall));
            out.threads = now
                .threads
                .iter()
                .map(|(name, s)| {
                    let before = prev.threads.iter().find(|(n, _)| n == name).map_or(0.0, |t| t.1);
                    (name.clone(), super::percent_of_core(s - before, wall))
                })
                .collect();
        }
    }
    // A reading less than 50 ms after the last would be mostly noise: keep
    // the earlier one as the baseline.
    if previous.as_ref().is_none_or(|p| at.duration_since(p.at).as_secs_f64() >= 0.05) {
        *previous = Some(Previous { at, process_s: now.process_s, threads: now.threads });
    }
    out
}

struct Reading {
    process_s: f64,
    resident_bytes: Option<u64>,
    threads: Vec<(String, f64)>,
}

#[cfg(target_os = "macos")]
fn read() -> Option<Reading> {
    mach::read()
}

#[cfg(not(target_os = "macos"))]
fn read() -> Option<Reading> {
    None
}

#[cfg(target_os = "macos")]
mod mach {
    use std::ffi::c_void;
    use std::os::raw::{c_char, c_int};

    use super::Reading;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct TimeValue {
        seconds: i32,
        microseconds: i32,
    }

    impl TimeValue {
        fn secs(self) -> f64 {
            self.seconds as f64 + self.microseconds as f64 / 1e6
        }
    }

    /// `thread_basic_info`.
    #[repr(C)]
    #[derive(Default)]
    #[allow(dead_code)]
    struct ThreadBasicInfo {
        user_time: TimeValue,
        system_time: TimeValue,
        cpu_usage: i32,
        policy: i32,
        run_state: i32,
        flags: i32,
        suspend_count: i32,
        sleep_time: i32,
    }

    /// `mach_task_basic_info`.
    #[repr(C)]
    #[derive(Default)]
    #[allow(dead_code)]
    struct TaskBasicInfo {
        virtual_size: u64,
        resident_size: u64,
        resident_size_max: u64,
        user_time: TimeValue,
        system_time: TimeValue,
        policy: i32,
        suspend_count: i32,
    }

    /// `struct timeval` on 64-bit macOS.
    #[repr(C)]
    #[derive(Default)]
    struct Timeval {
        sec: i64,
        usec: i32,
    }

    /// `struct rusage`: two times, then fourteen longs.
    #[repr(C)]
    #[derive(Default)]
    #[allow(dead_code)]
    struct Rusage {
        utime: Timeval,
        stime: Timeval,
        rest: [i64; 14],
    }

    const THREAD_BASIC_INFO: u32 = 3;
    const MACH_TASK_BASIC_INFO: u32 = 20;
    const RUSAGE_SELF: c_int = 0;

    unsafe extern "C" {
        static mach_task_self_: u32;
        fn task_threads(task: u32, list: *mut *mut u32, count: *mut u32) -> c_int;
        fn thread_info(thread: u32, flavor: u32, info: *mut i32, count: *mut u32) -> c_int;
        fn task_info(task: u32, flavor: u32, info: *mut i32, count: *mut u32) -> c_int;
        fn mach_port_deallocate(task: u32, name: u32) -> c_int;
        fn vm_deallocate(task: u32, address: usize, size: usize) -> c_int;
        fn pthread_from_mach_thread_np(thread: u32) -> *mut c_void;
        fn pthread_getname_np(thread: *mut c_void, name: *mut c_char, len: usize) -> c_int;
        fn getrusage(who: c_int, usage: *mut Rusage) -> c_int;
    }

    fn task() -> u32 {
        // SAFETY: the process's own task port, set before `main`.
        unsafe { mach_task_self_ }
    }

    pub fn read() -> Option<Reading> {
        let mut usage = Rusage::default();
        // SAFETY: `getrusage` fills the whole struct it is given, which
        // matches the C layout above.
        if unsafe { getrusage(RUSAGE_SELF, &mut usage) } != 0 {
            return None;
        }
        let process_s = secs(&usage.utime) + secs(&usage.stime);
        Some(Reading { process_s, resident_bytes: resident(), threads: threads() })
    }

    fn secs(t: &Timeval) -> f64 {
        t.sec as f64 + t.usec as f64 / 1e6
    }

    fn resident() -> Option<u64> {
        let mut info = TaskBasicInfo::default();
        let mut count = (std::mem::size_of::<TaskBasicInfo>() / 4) as u32;
        // SAFETY: the buffer is `count` 32-bit words, the size the flavor
        // fills; `task()` is this process's own task port.
        let kr = unsafe { task_info(task(), MACH_TASK_BASIC_INFO, (&mut info as *mut TaskBasicInfo).cast(), &mut count) };
        (kr == 0).then_some(info.resident_size)
    }

    /// Each live thread's name and total CPU seconds, same names summed.
    fn threads() -> Vec<(String, f64)> {
        let mut list: *mut u32 = std::ptr::null_mut();
        let mut count = 0u32;
        // SAFETY: on success the kernel fills `list` with `count` thread
        // ports, which are released below.
        let task = task();
        if unsafe { task_threads(task, &mut list, &mut count) } != 0 || list.is_null() {
            return Vec::new();
        }
        let ports = unsafe { std::slice::from_raw_parts(list, count as usize) }.to_vec();
        let mut out: Vec<(String, f64)> = Vec::new();
        for port in &ports {
            let mut info = ThreadBasicInfo::default();
            let mut words = (std::mem::size_of::<ThreadBasicInfo>() / 4) as u32;
            // SAFETY: the buffer holds `words` 32-bit words, the size the
            // flavor fills.
            let kr = unsafe { thread_info(*port, THREAD_BASIC_INFO, (&mut info as *mut ThreadBasicInfo).cast(), &mut words) };
            if kr != 0 {
                continue;
            }
            let cpu = info.user_time.secs() + info.system_time.secs();
            let name = name_of(*port);
            match out.iter_mut().find(|(n, _)| *n == name) {
                Some(entry) => entry.1 += cpu,
                None => out.push((name, cpu)),
            }
        }
        for port in &ports {
            // SAFETY: each port came from `task_threads` and is released once.
            unsafe { mach_port_deallocate(task, *port) };
        }
        // SAFETY: the list was allocated by the kernel for this task, with
        // `count` 32-bit entries.
        unsafe { vm_deallocate(task, list as usize, count as usize * std::mem::size_of::<u32>()) };
        out
    }

    fn name_of(port: u32) -> String {
        // SAFETY: a null pthread (a thread made outside pthreads) is
        // checked before use; the buffer is 64 bytes and the call
        // NUL-terminates within its length.
        unsafe {
            let thread = pthread_from_mach_thread_np(port);
            if thread.is_null() {
                return "unnamed".to_owned();
            }
            let mut buf = [0 as c_char; 64];
            if pthread_getname_np(thread, buf.as_mut_ptr(), buf.len()) != 0 {
                return "unnamed".to_owned();
            }
            let bytes: Vec<u8> = buf.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
            if bytes.is_empty() { "unnamed".to_owned() } else { String::from_utf8_lossy(&bytes).into_owned() }
        }
    }
}
