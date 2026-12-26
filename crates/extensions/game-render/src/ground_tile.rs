//! A listed ground material's picture for the live ground
//! (docs/apps/studio/ground.md, "What it is made of"): the shader and its
//! pictures read from the level whose ground it is, whatever level is running,
//! and put together as a square that repeats
//! ([`blockout_build::ground::tile`]).

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use blockout_build::ground::{self, Found, Laid, Picture, Source};
use native_render::gpu::Image;

use crate::native_decorators_glue::Raw;

/// How each shader lies on its level, measured once a run: grass and dirt are
/// often one shader's two pictures.
static LAID: LazyLock<Mutex<HashMap<&'static str, Arc<Laid>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// `source`'s square, or why there is none. Reads the level's file and its
/// faces: for a thread of its own.
pub(crate) fn read(source: &'static Source) -> Result<Image, String> {
    let (mut map, mut files) = crate::native_map::open(source.map).map_err(|e| e.to_string())?;
    let found = Found::open(&mut map, source).map_err(|e| e.to_string())?;
    let known = LAID.lock().unwrap_or_else(|e| e.into_inner()).get(source.shader).cloned();
    let laid = match known {
        Some(laid) => laid,
        None => {
            let laid = ground::laid(&mut map, &mut Raw(&mut files), found.shader).map_err(|e| e.to_string())?;
            let laid = Arc::new(laid.ok_or("no face of the level is drawn with it")?);
            LAID.lock().unwrap_or_else(|e| e.into_inner()).insert(source.shader, Arc::clone(&laid));
            laid
        }
    };
    let mut picture = |id| {
        let image = native_render::load::decode_first(&mut map, &mut files, id)?;
        Some(Picture { width: image.width, height: image.height, rgba: image.rgba.clone() })
    };
    let tile = found.tile(&laid, &mut picture).ok_or("a picture of it does not read")?;
    logging::info!(
        target: "instance_draw", "{}: one turn is {:.0} by {:.0} units on {}, {} texels a tile",
        source.name(), laid.span[0], laid.span[1], source.map, tile.width
    );
    Ok(image(tile))
}

/// `p` with every smaller size of it.
fn image(p: Picture) -> Image {
    crate::instance_draw::with_sizes(p.width, p.height, p.rgba)
}

/// `picture`, whose own repeat is `units`, repeated to fill a tile.
pub(crate) fn filled(picture: &Image, units: f32) -> Option<Image> {
    let p = Picture { width: picture.width, height: picture.height, rgba: picture.rgba.clone() };
    ground::repeated(&p, (ground::TILE / units).round().max(1.0) as u32).map(image)
}
