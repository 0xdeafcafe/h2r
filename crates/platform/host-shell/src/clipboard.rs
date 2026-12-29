//! Pictures on the system's clipboard, as PNG. Text goes through the window's
//! own clipboard. `None` everywhere where [`crate::Offer::CopyPicture`] is
//! not offered.

/// How often something was copied, in any app.
pub fn count() -> Option<isize> {
    crate::outside().ok()?;
    crate::sys::pictures::count()
}

/// Copies a PNG. Answers the count after it.
pub fn put(png: &[u8]) -> Option<isize> {
    crate::outside_to(|| "copy a picture".to_owned()).ok()?;
    crate::sys::pictures::put(png)
}

/// The picture that was copied last, as a PNG.
pub fn take() -> Option<Vec<u8>> {
    crate::outside().ok()?;
    crate::sys::pictures::take()
}
