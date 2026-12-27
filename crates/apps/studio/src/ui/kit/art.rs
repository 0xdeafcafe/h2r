//! The product's own pictures: the ring over the Start Page, and Cortana
//! in front of it on the splash (`scripts/splash-ring` makes both). A part
//! that draws one asks for it, and [`upload`] puts it on the GPU for the
//! next frame. The browser build carries neither.

use std::cell::Cell;

use super::card::Shown;

/// A picture of the product's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Art {
    /// The ring alone, long and low.
    Ring,
    /// Cortana before the ring: the whole ground of the splash.
    Splash,
}

thread_local! {
    static WANTED: Cell<[bool; 2]> = const { Cell::new([false; 2]) };
    static SHOWN: Cell<[Option<Shown>; 2]> = const { Cell::new([None; 2]) };
}

impl Art {
    /// It, once it is on the GPU.
    pub(crate) fn picture(self) -> Option<Shown> {
        let mut wanted = WANTED.get();
        wanted[self as usize] = true;
        WANTED.set(wanted);
        SHOWN.get()[self as usize]
    }

    #[cfg(feature = "native")]
    fn png(self) -> &'static [u8] {
        match self {
            Art::Ring => include_bytes!("../../../assets/about/ring-wide.png"),
            Art::Splash => include_bytes!("../../../assets/about/splash.png"),
        }
    }

    /// Its pixels, read once a run.
    #[cfg(feature = "native")]
    pub(crate) fn pixels(self) -> Option<&'static std::sync::Arc<crate::app::map_pack::Picture>> {
        use std::sync::{Arc, OnceLock};
        static READ: [OnceLock<Option<Arc<crate::app::map_pack::Picture>>>; 2] = [const { OnceLock::new() }; 2];
        READ[self as usize]
            .get_or_init(|| {
                let rgba = image::load_from_memory(self.png()).ok()?.to_rgba8();
                Some(Arc::new(crate::app::map_pack::Picture { width: rgba.width(), height: rgba.height(), rgba: rgba.into_raw() }))
            })
            .as_ref()
    }
}

/// Put what was asked for last frame on the GPU (`Studio::frame`, which
/// has it). One that shows is looked up every frame, asked for or not: its
/// id is of the renderer of that frame, and of no other.
#[cfg(feature = "native")]
pub(crate) fn upload(gpu: &mut crate::viewport::Gpu<'_>, pictures: &mut crate::ui::map_list::MapListUi) {
    let wanted = WANTED.replace([false; 2]);
    let mut shown = SHOWN.get();
    for (art, key) in [(Art::Ring, "kit:ring"), (Art::Splash, "kit:splash")] {
        if wanted[art as usize] || shown[art as usize].is_some() {
            shown[art as usize] = art.pixels().and_then(|p| Some((pictures.picture(gpu, key, p)?, [p.width, p.height])));
        }
    }
    SHOWN.set(shown);
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    #[test]
    fn the_pictures_read_at_two_pixels_a_point() {
        let size = |art: Art| art.pixels().map(|p| [p.width, p.height]);
        assert_eq!(size(Art::Splash), Some(super::super::splash::SIZE.map(|v| v as u32 * 2)));
        assert!(size(Art::Ring).is_some_and(|[w, h]| w > 5 * h));
    }
}
