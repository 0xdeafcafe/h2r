//! Pictures read from PNG and JPEG files: a package's own among them.

use std::path::Path;
use std::sync::Arc;

use crate::app::flat_picture::picture;
use crate::app::map_pack::Picture;

/// A package's picture: its `[package] image`, a PNG or JPEG inside the
/// package directory.
pub fn package_picture(dir: &Path, image: &str) -> Option<Arc<Picture>> {
    // Inside the package only, as the manifest's other files.
    let rel = content::manifest::relative(image).ok()?;
    file_picture(&dir.join(rel))
}

/// The PNG or JPEG at `path` as a picture.
pub(in crate::app) fn file_picture(path: &Path) -> Option<Arc<Picture>> {
    let bytes = hostfs::read(path).ok()?;
    let (w, h, rgba) = content::map_list::decode_image(&bytes).ok()?;
    picture(u32::try_from(w).ok()?, u32::try_from(h).ok()?, rgba)
}
