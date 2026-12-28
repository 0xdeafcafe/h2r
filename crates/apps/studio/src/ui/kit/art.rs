//! The product's own pictures. A part asks for one and [`upload`] puts it
//! on the GPU for the next frame. The browser build does not carry them.

use std::cell::Cell;

use super::card::Shown;

/// A picture of the product's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Art {
    /// Cortana before the ring: the whole ground of the splash.
    Splash,
    /// The original illustrations in the New Asset drawings.
    NewVehicle,
    NewWeapon,
    NewSkybox,
}

thread_local! {
    static WANTED: [Cell<bool>; Art::LEN] = const { [const { Cell::new(false) }; Art::LEN] };
    static SHOWN: [Cell<Option<Shown>>; Art::LEN] = const { [const { Cell::new(None) }; Art::LEN] };
}

impl Art {
    const LEN: usize = Self::NewSkybox as usize + 1;
    #[cfg(feature = "native")]
    const ALL: [Self; Self::LEN] = [Self::Splash, Self::NewVehicle, Self::NewWeapon, Self::NewSkybox];

    /// It, once it is on the GPU.
    pub(crate) fn picture(self) -> Option<Shown> {
        WANTED.with(|wanted| wanted[self as usize].set(true));
        SHOWN.with(|shown| shown[self as usize].get())
    }

    #[cfg(feature = "native")]
    fn source(self) -> (&'static str, &'static [u8]) {
        match self {
            Self::Splash => ("kit:splash", include_bytes!("../../../assets/about/splash.png")),
            Self::NewVehicle => ("kit:new-vehicle", include_bytes!("../../../assets/new-asset/vehicle.jpg")),
            Self::NewWeapon => ("kit:new-weapon", include_bytes!("../../../assets/new-asset/weapon.jpg")),
            Self::NewSkybox => ("kit:new-skybox", include_bytes!("../../../assets/new-asset/skybox.jpg")),
        }
    }

    /// Its pixels, read once a run.
    #[cfg(feature = "native")]
    pub(crate) fn pixels(self) -> Option<&'static std::sync::Arc<crate::app::map_pack::Picture>> {
        use std::sync::{Arc, OnceLock};
        type Pixels = Option<Arc<crate::app::map_pack::Picture>>;
        static READ: [OnceLock<Pixels>; Art::LEN] = [const { OnceLock::new() }; Art::LEN];
        READ[self as usize].get_or_init(|| {
            let rgba = image::load_from_memory(self.source().1).ok()?.to_rgba8();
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
    for art in Art::ALL {
        let wanted = WANTED.with(|pending| pending[art as usize].replace(false));
        SHOWN.with(|shown| {
            let slot = &shown[art as usize];
            if wanted || slot.get().is_some() {
                slot.set(art.pixels().and_then(|p| Some((pictures.picture(gpu, art.source().0, p)?, [p.width, p.height]))));
            }
        });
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

    #[test]
    fn the_new_asset_card_art_decodes() {
        for (art, size) in [
            (Art::NewVehicle, [556, 300]),
            (Art::NewWeapon, [556, 300]),
            (Art::NewSkybox, [1056, 600]),
        ] {
            assert_eq!(art.pixels().map(|p| [p.width, p.height]), Some(size), "{art:?}");
        }
    }
}
