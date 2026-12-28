//! The file system the data root lives on (docs/formats/hostfs/hostfs.md).
//!
//! Natively `hostfs::` is `std::fs`: `use hostfs as fs` or `hostfs::read`
//! is the same code as `std::fs::read`. On `wasm32` the same names are the
//! [`api`] over a [`Fs`] (an empty [`MemFs`] until the page
//! [`install`]s another), because `std::fs` has nothing to open there. A
//! reader of the data root calls `hostfs::` for files and
//! [`PathExt`] for `exists`/`is_dir`/`is_file`/`canonicalize` (a `Path`'s own methods go
//! through `std::fs`, which finds nothing in the browser).

mod api;
mod fs;
mod mem;
mod overlay;
mod pack;

pub use api::{install, installed, scoped};
pub use fs::{FileOps, Fs, OpenFlags, Stat};
pub use mem::MemFs;
pub use overlay::{Overlay, ReadOnly};
pub use pack::{AUTO_SYNC, Backing, Opened, PackFs, Synced};

/// A relative file name or virtual filesystem path as written into a
/// portable document. Only the host's path separator is converted.
pub fn slash_path(path: &std::path::Path) -> String {
    let text = path.to_string_lossy();
    if std::path::MAIN_SEPARATOR == '/' {
        text.into_owned()
    } else {
        text.replace(std::path::MAIN_SEPARATOR, "/")
    }
}

/// The `std::fs`-shaped functions over a [`Fs`], on every target: host
/// tests run the browser's code through this.
pub mod portable {
    pub use crate::api::*;
}

#[cfg(not(target_arch = "wasm32"))]
pub use std::fs::*;

#[cfg(target_arch = "wasm32")]
pub use api::*;

/// A number that differs between processes, for temporary file names:
/// `std::process::id()` natively. The browser has one process, and
/// `std::process::id()` panics on `wasm32-unknown-unknown`.
pub fn tmp_id() -> u32 {
    #[cfg(not(target_arch = "wasm32"))]
    return std::process::id();
    #[cfg(target_arch = "wasm32")]
    return 0;
}

/// `Path::exists`, `is_dir`, `is_file` and `canonicalize` on the data root's file system.
pub trait PathExt {
    fn fs_exists(&self) -> bool;
    fn fs_is_dir(&self) -> bool;
    fn fs_is_file(&self) -> bool;
    fn fs_canonicalize(&self) -> std::io::Result<std::path::PathBuf>;
}

#[cfg(not(target_arch = "wasm32"))]
impl PathExt for std::path::Path {
    fn fs_exists(&self) -> bool {
        self.exists()
    }
    fn fs_is_dir(&self) -> bool {
        self.is_dir()
    }
    fn fs_is_file(&self) -> bool {
        self.is_file()
    }
    fn fs_canonicalize(&self) -> std::io::Result<std::path::PathBuf> {
        self.canonicalize()
    }
}

#[cfg(target_arch = "wasm32")]
impl PathExt for std::path::Path {
    fn fs_exists(&self) -> bool {
        api::exists(self).unwrap_or(false)
    }
    fn fs_is_dir(&self) -> bool {
        api::is_dir(self)
    }
    fn fs_is_file(&self) -> bool {
        api::is_file(self)
    }
    fn fs_canonicalize(&self) -> std::io::Result<std::path::PathBuf> {
        api::canonicalize(self)
    }
}

#[cfg(test)]
mod tests;
