//! The clipboard's picture, as the `PNG` that browsers, Office and the Snipping
//! Tool give and take.

use windows_sys::Win32::Foundation::{GlobalFree, HANDLE};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};

/// The clipboard, open until this is dropped. Another app may have it.
struct Open;

impl Open {
    fn new() -> Option<Open> {
        // SAFETY: no window has to own it.
        (unsafe { OpenClipboard(std::ptr::null_mut()) } != 0).then_some(Open)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: this thread opened it.
        unsafe { CloseClipboard() };
    }
}

fn png() -> Option<u32> {
    // SAFETY: the name ends in a zero.
    let format = unsafe { RegisterClipboardFormatW(windows_sys::core::w!("PNG")) };
    (format != 0).then_some(format)
}

/// How often something was copied, in any app.
pub(crate) fn count() -> Option<isize> {
    // SAFETY: a plain getter.
    Some(unsafe { GetClipboardSequenceNumber() } as isize)
}

/// Puts a PNG's bytes there, and answers the count after it.
pub(crate) fn put(bytes: &[u8]) -> Option<isize> {
    let format = png()?;
    // SAFETY: the memory is `bytes.len()` long and written only while
    // locked. The clipboard owns it once it took it, and it is freed
    // here when it did not.
    let took = unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
        if memory.is_null() {
            return None;
        }
        let to = GlobalLock(memory);
        if !to.is_null() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), to.cast::<u8>(), bytes.len());
            GlobalUnlock(memory);
        }
        let open = if to.is_null() { None } else { Open::new() };
        let took = open.is_some() && EmptyClipboard() != 0 && !SetClipboardData(format, memory as HANDLE).is_null();
        if !took {
            GlobalFree(memory);
        }
        took
    };
    took.then(count).flatten()
}

/// The PNG that is there.
pub(crate) fn take() -> Option<Vec<u8>> {
    let format = png()?;
    let _open = Open::new()?;
    // SAFETY: the clipboard keeps the memory while it is open, and it is
    // read only while locked, for the length it has.
    unsafe {
        let memory = GetClipboardData(format);
        if memory.is_null() {
            return None;
        }
        let from = GlobalLock(memory);
        if from.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(from.cast::<u8>(), GlobalSize(memory)).to_vec();
        GlobalUnlock(memory);
        Some(bytes)
    }
}
