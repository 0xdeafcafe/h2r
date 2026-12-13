//! C ABI in ship/platform/quest/app/src/main/cpp/quest_game.h.
use input_hands::headset::{Headset, PadSample};
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::Path;
use std::time::Instant;

#[link(name = "log")]
unsafe extern "C" {
    fn __android_log_write(priority: i32, tag: *const c_char, msg: *const c_char) -> i32;
}

pub(crate) fn log(priority: i32, message: &str) {
    if let Ok(s) = CString::new(message) {
        // SAFETY: both strings live through the log call.
        unsafe { __android_log_write(priority, c"h2quest".as_ptr(), s.as_ptr()) };
    }
}

/// Matches pose.h. Keep the C bit masks 32-bit until the pad boundary.
#[repr(C)]
pub struct Pad {
    b: u32,
    edge: u32,
    lx: f32,
    ly: f32,
    rx: f32,
    ry: f32,
    lt: f32,
    rt: f32,
    lg: f32,
    rg: f32,
    touch: u32,
}
const _: () = assert!(size_of::<Pad>() == 44);

pub struct Game {
    shell: app::embedded::Embedded,
    pad: Headset,
    shown: bool,
    launch: crate::launch::Launch,
}

/// # Safety
/// Called once per activity on its XR thread. Both JNI globals must outlive
/// every guest and device thread, including the audio backend.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn quest_init(vm: *mut c_void, activity: *mut c_void) {
    unsafe { ndk_context::initialize_android_context(vm, activity) };
    std::panic::set_hook(Box::new(|report| log(6, &report.to_string())));
}

/// # Safety
/// See quest_init. Called after quest_stop, before releasing the JNI global.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn quest_release() {
    unsafe { ndk_context::release_android_context() };
}

/// # Safety
/// Paths are UTF-8 C strings, stamp is the APK asset of stamp_len bytes,
/// window stays alive through quest_stop, error points to 256 writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn quest_start(
    window: *mut c_void,
    width: u32,
    height: u32,
    files: *const c_char,
    libs: *const c_char,
    stamp: *const u8,
    stamp_len: usize,
    error: *mut c_char,
) -> *mut Game {
    // SAFETY: files points to the activity's NUL-terminated data path.
    let Ok(root) = unsafe { CStr::from_ptr(files) }.to_str() else {
        unsafe { report(error, "Invalid game directory") };
        return std::ptr::null_mut();
    };
    let files = Path::new(root);
    let launch = crate::launch::Launch::new(files);
    let start = || -> Result<app::embedded::Embedded, String> {
        // SAFETY: the activity provides both strings and the mapped asset for this call.
        let (libs, expected) = unsafe {
            (
                CStr::from_ptr(libs),
                std::slice::from_raw_parts(stamp, stamp_len),
            )
        };
        let libs = Path::new(libs.to_str().map_err(|_| "Invalid app directory")?);
        super::check_pack(files, expected)?;
        let layout = h2host::Layout::for_android(files, libs);
        // SAFETY: the OpenXR surface owns this window for the shell's lifetime.
        let (shell, _) = unsafe { h2host::start_in(window, (width, height), layout) }
            .map_err(|e| format!("{e:#}"))?;
        log(4, &shell.adapter_summary());
        log(4, "Standalone guest started");
        Ok(shell)
    };
    match std::panic::catch_unwind(start)
        .unwrap_or_else(|_| Err("Game startup failed. Check the h2quest log.".into()))
    {
        Ok(shell) => Box::into_raw(Box::new(Game {
            shell,
            pad: Headset::global(),
            shown: false,
            launch,
        })),
        Err(e) => {
            launch.mark("failed");
            unsafe { report(error, &e) };
            std::ptr::null_mut()
        }
    }
}

unsafe fn report(error: *mut c_char, reason: &str) {
    log(6, reason);
    let n = reason.len().min(255);
    unsafe {
        std::ptr::copy_nonoverlapping(reason.as_ptr(), error.cast(), n);
        error.add(n).write(0);
    }
}

/// # Safety
/// Live game, valid pad, two writable u16 motors and 256 writable error bytes.
/// Only call when the Android surface is visible and the app has focus.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn quest_frame(
    game: &mut Game,
    pad: &Pad,
    motors: &mut [u16; 2],
    error: *mut c_char,
) -> i32 {
    if let Some(exit) = game.shell.guest_exit() {
        let (code, text) = h2host::stopped(exit);
        if code != 1 || !game.shown {
            game.launch.mark("failed");
        }
        unsafe { report(error, &text) };
        return -code;
    }
    game.pad.push(
        PadSample {
            b: pad.b as u16,
            edge: pad.edge as u16,
            lx: pad.lx,
            ly: pad.ly,
            rx: pad.rx,
            ry: pad.ry,
            lt: pad.lt,
            rt: pad.rt,
            lg: pad.lg,
            rg: pad.rg,
            touch: pad.touch as u8,
        },
        Instant::now(),
        true,
    );
    let rumble = game.pad.rumble();
    *motors = [rumble.left_motor, rumble.right_motor];
    game.shell.redraw();
    if !game.shown && game.shell.has_game_frame() {
        game.launch.mark("frame");
        log(4, "First local game frame presented");
        game.shown = true;
    }
    i32::from(game.shell.has_picture())
}

#[unsafe(no_mangle)]
pub extern "C" fn quest_pause(game: &Game, paused: bool) {
    if paused {
        game.pad.clear();
    }
    game.shell.set_paused(paused);
}

/// # Safety
/// Consumes the unique pointer from quest_start exactly once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn quest_stop(game: *mut Game) {
    let game = unsafe { Box::from_raw(game) };
    game.pad.clear();
    let report = game.shell.stop();
    log(4, &format!("Standalone guest stopped: {:?}", report.guest));
}
