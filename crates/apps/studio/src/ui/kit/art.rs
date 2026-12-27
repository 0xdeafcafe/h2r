//! The product's own picture: Cortana before the ring, on the splash
//! (`scripts/splash-ring` makes it). A part that draws it asks for it, and
//! [`upload`] puts it on the GPU for the next frame. The browser build does
//! not carry it.

use std::cell::Cell;

use super::card::Shown;

/// A picture of the product's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Art {
    /// Cortana before the ring: the whole ground of the splash.
    Splash,
}

thread_local! {
    static WANTED: Cell<bool> = const { Cell::new(false) };
    static SHOWN: Cell<Option<Shown>> = const { Cell::new(None) };
}

impl Art {
    /// It, once it is on the GPU.
    pub(crate) fn picture(self) -> Option<Shown> {
        WANTED.set(true);
        SHOWN.get()
    }

    #[cfg(feature = "native")]
    fn png(self) -> &'static [u8] {
        match self {
            Art::Splash => include_bytes!("../../../assets/about/splash.png"),
        }
    }

    /// Its pixels, read once a run.
    #[cfg(feature = "native")]
    pub(crate) fn pixels(self) -> Option<&'static std::sync::Arc<crate::app::map_pack::Picture>> {
        use std::sync::{Arc, OnceLock};
        static READ: OnceLock<Option<Arc<crate::app::map_pack::Picture>>> = OnceLock::new();
        READ.get_or_init(|| {
            let rgba = image::load_from_memory(self.png()).ok()?.to_rgba8();
            Some(Arc::new(crate::app::map_pack::Picture { width: rgba.width(), height: rgba.height(), rgba: rgba.into_raw() }))
        })
        .as_ref()
    }
}

/// Put it on the GPU, if it was asked for last frame (`Studio::frame`,
/// which has it). While it shows it is looked up every frame, asked for or
/// not: its id is of the renderer of that frame, and of no other.
#[cfg(feature = "native")]
pub(crate) fn upload(gpu: &mut crate::viewport::Gpu<'_>, pictures: &mut crate::ui::map_list::MapListUi) {
    if WANTED.replace(false) || SHOWN.get().is_some() {
        SHOWN.set(Art::Splash.pixels().and_then(|p| Some((pictures.picture(gpu, "kit:splash", p)?, [p.width, p.height]))));
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    #[test]
    fn the_picture_reads_at_two_pixels_a_point() {
        let size = Art::Splash.pixels().map(|p| [p.width, p.height]);
        assert_eq!(size, Some(super::super::splash::SIZE.map(|v| v as u32 * 2)));
    }
}
