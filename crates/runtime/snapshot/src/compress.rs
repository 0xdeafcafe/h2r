//! zstd for compressed sections and RAM frames, with the `zstd` feature
//! (on by default). zstd is C, which the browser build does not compile
//! (docs/runtime/web-runtime/web-runtime.md): without the feature every call answers
//! `Unsupported`, so a compressed section or RAM image can be neither
//! written nor read there, and stored sections still work.

use std::io;

#[cfg(feature = "zstd")]
pub(crate) fn compress(bytes: &[u8], level: i32) -> io::Result<Vec<u8>> {
    zstd::bulk::compress(bytes, level)
}

#[cfg(feature = "zstd")]
pub(crate) fn decompress(bytes: &[u8], capacity: usize) -> io::Result<Vec<u8>> {
    zstd::bulk::decompress(bytes, capacity)
}

// A Vec, not a slice: zstd fills its spare capacity and sets its length.
#[cfg(feature = "zstd")]
#[allow(clippy::ptr_arg)]
pub(crate) fn decompress_to_buffer(bytes: &[u8], out: &mut Vec<u8>) -> io::Result<usize> {
    zstd::bulk::decompress_to_buffer(bytes, out)
}

#[cfg(not(feature = "zstd"))]
fn unsupported() -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, "snapshot built without zstd")
}

#[cfg(not(feature = "zstd"))]
pub(crate) fn compress(_bytes: &[u8], _level: i32) -> io::Result<Vec<u8>> {
    Err(unsupported())
}

#[cfg(not(feature = "zstd"))]
pub(crate) fn decompress(_bytes: &[u8], _capacity: usize) -> io::Result<Vec<u8>> {
    Err(unsupported())
}

#[cfg(not(feature = "zstd"))]
pub(crate) fn decompress_to_buffer(_bytes: &[u8], _out: &mut Vec<u8>) -> io::Result<usize> {
    Err(unsupported())
}
