//! The open water of a structure BSP (docs/engine/render-bridge/display.md,
//! "The water end"): the first of its water definitions (`sbsp +0x214`), a
//! grid the game draws round the camera at one height, out to the horizon.

use std::io::{Read, Seek};

use map::{Map, TagId};

use crate::Result;
use crate::bytes::{f32_at, u32_at};
use crate::geometry::TagView;

/// The water definitions block of a structure BSP, and a definition's size.
const DEFINITIONS: usize = 0x214;
const DEFINITION: usize = 0xac;
const SHADER: usize = 0x4;
/// The colour the water goes to in the distance.
const HORIZON: usize = 0x58;
/// Its grid's angle: with it zero the game draws nothing (`0x0003ca90`).
const ANGLE: usize = 0x7c;
const HEIGHT: usize = 0x84;
/// How far from the eye the grid goes.
const FAR: usize = 0x88;
const FOG_NEAR: usize = 0xa0;
const FOG_FAR: usize = 0xa4;

/// How open water goes to one colour with the distance from the eye.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    pub near: f32,
    pub far: f32,
    /// On the screen, 0 to 1.
    pub colour: [f32; 3],
}

/// Open water the game draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ocean {
    pub shader: TagId,
    pub height: f32,
    /// How far from the eye it is drawn, world units.
    pub far: f32,
    /// None where the definition's distances are not a range.
    pub fog: Option<Fog>,
}

/// The open water of `bsp`, if the game draws any.
pub fn read<R: Read + Seek>(map: &mut Map<R>, bsp: TagId) -> Result<Option<Ocean>> {
    let Some(location) = map.tag(bsp)?.location else { return Ok(None) };
    let bytes = map.read_tag_bytes(bsp)?;
    of(&TagView::new(&bytes, location.address))
}

/// [`read`] from a BSP's payload. The game draws no more than the first
/// definition, and nothing with the angle zero or the shader null
/// (`0x0003c42c`).
pub fn of(bsp: &TagView<'_>) -> Result<Option<Ocean>> {
    // A tag that ends before the block has none.
    let Ok(record) = bsp.at(0, DEFINITIONS + 8) else { return Ok(None) };
    let block = bsp.block(record, DEFINITIONS, DEFINITION)?;
    let Some(d) = block.first() else { return Ok(None) };
    let (shader, height) = (TagId(u32_at(d, SHADER)), f32_at(d, HEIGHT));
    if shader == TagId::NULL || f32_at(d, ANGLE) == 0.0 || !height.is_finite() {
        return Ok(None);
    }
    let (near, far) = (f32_at(d, FOG_NEAR), f32_at(d, FOG_FAR));
    let colour: [f32; 3] = std::array::from_fn(|k| f32_at(d, HORIZON + 4 * k));
    let is_fog = near.is_finite() && far.is_finite() && far > near && colour.iter().all(|v| v.is_finite());
    let fog = is_fog.then(|| Fog { near, far, colour: colour.map(|v| v.clamp(0.0, 1.0)) });
    let far = Some(f32_at(d, FAR)).filter(|far| far.is_finite()).map_or(0.0, |far| far.max(0.0));
    Ok(Some(Ocean { shader, height, far, fog }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u32 = 0x1000;

    /// A BSP of `n` definitions, the first with these words.
    fn bsp(n: u32, words: &[(usize, u32)]) -> Vec<u8> {
        let first = DEFINITIONS + 8;
        let mut b = vec![0; first + DEFINITION * 2];
        b[DEFINITIONS..DEFINITIONS + 4].copy_from_slice(&n.to_le_bytes());
        b[DEFINITIONS + 4..first].copy_from_slice(&(BASE + first as u32).to_le_bytes());
        for (at, bits) in words {
            b[first + at..first + at + 4].copy_from_slice(&bits.to_le_bytes());
        }
        b
    }

    fn drawn(shader: u32, angle: f32, height: f32) -> Vec<(usize, u32)> {
        vec![(SHADER, shader), (ANGLE, angle.to_bits()), (HEIGHT, height.to_bits()), (FAR, 512.0f32.to_bits())]
    }

    fn read(bytes: &[u8]) -> Option<Ocean> {
        of(&TagView::new(bytes, BASE)).expect("the BSP reads")
    }

    #[test]
    fn open_water_is_the_first_definition_the_game_draws() {
        let height = |n, shader, angle, height| read(&bsp(n, &drawn(shader, angle, height))).map(|o| o.height);
        assert_eq!(height(1, 7, 0.8, -3.5), Some(-3.5));
        assert_eq!(height(2, 7, 0.8, 2.0), Some(2.0));
        assert_eq!(height(0, 7, 0.8, 2.0), None);
        assert_eq!(height(1, u32::MAX, 0.8, 2.0), None, "no shader");
        assert_eq!(height(1, 7, 0.0, 2.0), None, "no angle");
        assert_eq!(height(1, 7, 0.8, f32::NAN), None);
        assert_eq!(read(&[0; 0x40]), None, "a tag that ends before the block");
    }

    #[test]
    fn its_fog_is_a_range_or_nothing() {
        let mut words = drawn(7, 0.8, 0.0);
        let clear = read(&bsp(1, &words)).unwrap();
        assert_eq!((clear.shader, clear.far, clear.fog), (TagId(7), 512.0, None), "0 to 0 is no range");
        words.extend([(FOG_NEAR, 5.0f32.to_bits()), (FOG_FAR, 110.0f32.to_bits()), (HORIZON + 4, 0.5f32.to_bits())]);
        assert_eq!(read(&bsp(1, &words)).unwrap().fog, Some(Fog { near: 5.0, far: 110.0, colour: [0.0, 0.5, 0.0] }));
    }
}
