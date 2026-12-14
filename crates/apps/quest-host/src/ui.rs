//! The app's own screens drawn with the disc's dialog art and fonts, for the
//! C side (`h2quest_ui_draw` in ship/platform/quest/app/src/main/cpp/quest_ui.h).
//! The pack's `disc/` is read once, on the first call, on the XR thread; no
//! disc, or a failure, returns -1 and the app draws its own plain version.
use game_core::ui_kit::preview::Disc;
use game_core::ui_kit::quest_screens::{Kind, Row, Screen, draw};
use std::cell::RefCell;
use std::ffi::{CStr, c_char};
use std::path::Path;

/// Matches `struct h2q_screen` in quest_ui.h.
#[repr(C)]
pub struct UiScreen {
    kind: u32,
    focus: u32,
    disabled: u32,
    row_count: u32,
    prompt_count: u32,
    title: *const c_char,
    body: *const c_char,
    status: *const c_char,
    name: *const c_char,
    about: *const c_char,
    rows: [*const c_char; 8],
    values: [*const c_char; 8],
    prompt_glyphs: [u8; 3],
    prompt_words: [*const c_char; 3],
}

thread_local! {
    /// `None` until tried; `Some(None)` when the pack has no usable disc.
    static DISC: RefCell<Option<Option<Disc>>> = const { RefCell::new(None) };
}

/// # Safety
/// `p` is NULL or a NUL-terminated C string.
unsafe fn text(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

/// Draws `screen` into `out` (`w` by `h` RGBA8, straight alpha, rows from
/// the top): the panel centred, transparent around it. Returns 0 drawn, -1
/// no disc in `files`'s pack or the drawing failed, -2 `out` too small.
///
/// # Safety
/// `files` and the screen's strings are NUL-terminated (or NULL where the
/// struct allows), `out` holds `w * h * 4` writable bytes. XR thread only.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2quest_ui_draw(
    files: *const c_char,
    screen: &UiScreen,
    out: *mut u8,
    w: u32,
    h: u32,
) -> i32 {
    let files = unsafe { text(files) };
    let kind = if screen.kind == 0 { Kind::Menu } else { Kind::Dialog };
    let n = (screen.row_count as usize).min(8);
    let rows = (0..n)
        .map(|i| {
            // "Stats: On" is a label and its value
            let label = unsafe { text(screen.rows[i]) };
            let (label, value) = match label.split_once(": ") {
                Some((l, v)) => (l.to_string(), Some(v.to_string())),
                None => (label, None),
            };
            Row { label, value, disabled: screen.disabled & (1 << i) != 0 }
        })
        .collect();
    let prompts = (0..(screen.prompt_count as usize).min(3))
        .map(|i| (screen.prompt_glyphs[i] as char, unsafe { text(screen.prompt_words[i]) }))
        .collect();
    let s = Screen {
        kind,
        title: unsafe { text(screen.title) },
        body: unsafe { text(screen.body) },
        status: unsafe { text(screen.status) },
        name: unsafe { text(screen.name) },
        about: unsafe { text(screen.about) },
        rows,
        focus: screen.focus as usize,
        prompts,
    };
    let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        DISC.with(|d| {
            let mut d = d.borrow_mut();
            let disc = d.get_or_insert_with(|| {
                match Disc::open_pack(&Path::new(&files).join("disc")) {
                    Ok(disc) => Some(disc),
                    Err(e) => {
                        crate::android::log(5, &format!("ui: no disc art: {e:#}"));
                        None
                    }
                }
            });
            disc.as_ref().and_then(|disc| match draw(disc, &s) {
                Ok(v) => Some(v),
                Err(e) => {
                    crate::android::log(5, &format!("ui: draw failed: {e:#}"));
                    None
                }
            })
        })
    }));
    let Ok(Some((rgba, [pw, ph]))) = drawn else {
        return -1;
    };
    let (w, h) = (w as usize, h as usize);
    if pw > w || ph > h {
        return -2;
    }
    let out = unsafe { std::slice::from_raw_parts_mut(out, w * h * 4) };
    out.fill(0);
    let (x0, y0) = ((w - pw) / 2, (h - ph) / 2);
    for y in 0..ph {
        out[((y0 + y) * w + x0) * 4..][..pw * 4].copy_from_slice(&rgba[y * pw * 4..][..pw * 4]);
    }
    0
}
