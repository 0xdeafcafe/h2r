//! The scene's weather plates as draw plans (`0x00037a60`): the plate's
//! corners, layers, tint and the state it draws with. A plate is a
//! view-sized sheet, depth tested GREATER against the scene's depth
//! (it draws only where the scene is further than the sheet's depth word,
//! so it falls behind nearer geometry), faded in over the scene's depth
//! from the sheet's near end ([`crate::weather_fade`]) and blended
//! `ONE / INVSRCALPHA` over the scene colour, in slot 9
//! ([`WeatherPlate::SLOT`]).
//!
//! The guest places a plate with the test `0x0003a5c0`; a refused plate is
//! not drawn. The ribbon stage draws each placed plate ([`placed`],
//! `frame_graph::ribbons`); the guest's plate draw is never the answer.

use frame_scene::effect::WeatherPlate;

use crate::weather_fade::PlateCombiner;
use crate::{weather_place, weather_quad};

/// The depth comparison of a plate: `GREATER`, no depth write.
pub const DEPTH_GREATER: bool = true;

/// One layer of a plate: its bitmap and its scroll in texture space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layer {
    pub bitmap: u32,
    pub scroll: [f32; 2],
}

/// What a host draws for one plate.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// The sheet's four corners in view pixels, half a pixel in from the
    /// window's edges as the guest sets them: top left, top right, bottom
    /// right, bottom left.
    pub corners: [[f32; 2]; 4],
    pub layers: [Layer; 3],
    pub tint: [f32; 3],
    /// Depth test GREATER against the scene depth.
    pub depth_greater: bool,
}

/// The plan of `plate`.
pub fn plan(plate: &WeatherPlate) -> Plan {
    let [left, top, right, bottom] = plate.window.map(|v| f32::from(v) - 0.5);
    Plan {
        corners: [[left, top], [right, top], [right, bottom], [left, bottom]],
        layers: std::array::from_fn(|i| Layer { bitmap: plate.bitmaps[i], scroll: plate.scroll[i] }),
        tint: plate.tint,
        depth_greater: DEPTH_GREATER,
    }
}

/// The globals the plate's state function reads that no plate carries:
/// the engine target id (`[0x004858b8]`), which the draw does not use.
const TARGET: u16 = 0;

/// One plate ready to draw: its strip, and what its shader reads.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// Four vertices in strip order, [`STRIDE`] bytes each: the pixel
    /// position, then the three layers' coordinates.
    pub vertices: Vec<u8>,
    /// The sheet's window edges, half a pixel in: left, top, right, bottom.
    pub window: [f32; 4],
    /// Each layer as the fragment samples it ([`layer`]): the scrolled
    /// coordinates at the sheet's centre in `xy`, half its span in `zw`.
    pub layers: [[f32; 4]; 3],
    pub tint: [f32; 3],
    /// The sheet's W-buffer value: the scene draws behind it.
    pub w: f32,
    /// The sheet's view depth, in the camera's units (the state function's
    /// result, [`weather_quad::depth`]'s input): the plate covers what lies
    /// further than this.
    pub depth: f32,
    /// The pixel combiner's values (`weather_place::kind3`'s definition):
    /// the fade from the sheet's near end over the scene's depth, the
    /// layers' tints and the plate's colour.
    pub combiner: PlateCombiner,
    /// False when a layer's coordinates or scroll were not finite (that
    /// axis is drawn as 0).
    pub finite: bool,
}

/// A vertex's bytes: eight floats.
pub const STRIDE: u32 = 32;

/// A layer's scroll taken into `[0, 1)`, which samples the same texels:
/// the plate's sampler wraps (`ribbons::plate_item`, map flags 0). A value
/// that is not finite is 0.
pub fn wrapped(scroll: f32) -> f32 {
    if !scroll.is_finite() {
        return 0.0;
    }
    let f = scroll.rem_euclid(1.0);
    // `rem_euclid` of a small negative can round up to 1.0.
    if f >= 1.0 { 0.0 } else { f }
}

/// One layer as the plate's fragment samples it: the coordinates at the
/// sheet's centre plus `scroll`, taken into `[0, 1)` (the sampler wraps),
/// in `xy`; half the span from the top-left corner's coordinates
/// `top_left` to the bottom-right corner's `bottom_right` in `zw`.
///
/// The guest's quad is affine (corners `-size` and `size`), so the
/// fragment computes its coordinates and their gradient from its place on
/// the sheet (`fs_strip_plate`) rather than interpolating them and taking
/// the 2x2 quad's derivative. With interpolated coordinates Delta Halo's
/// plate (lab job 0024) sampled another mip in 2-pixel stripes: the first
/// quad column of every 32-pixel tile and a diagonal from the tile's
/// corner in the strip's second triangle, and the sheet's first quad row
/// and column in its first. That is the derivative of Apple's tile-relative
/// interpolation, not the coordinates' value: the scroll taken into
/// `[0, 1)` (lab job 0026) left the stripes as they were.
///
/// Worked in `f64`, so corners up to `f32::MAX` keep a finite half span. A
/// value that is not finite is 0, and the second result is false.
pub fn layer(top_left: [f32; 2], bottom_right: [f32; 2], scroll: [f32; 2]) -> ([f32; 4], bool) {
    let mut finite = true;
    let mut axis = |i: usize| -> (f32, f32) {
        let (a, b, s) = (f64::from(top_left[i]), f64::from(bottom_right[i]), f64::from(scroll[i]));
        let (centre, half) = ((a + b) / 2.0 + s, (b - a) / 2.0);
        if !centre.is_finite() || !half.is_finite() {
            finite = false;
            return (0.0, 0.0);
        }
        let f = centre.rem_euclid(1.0) as f32;
        (if f >= 1.0 { 0.0 } else { f }, half as f32)
    };
    let ((u, du), (v, dv)) = (axis(0), axis(1));
    ([u, v, du, dv], finite)
}

/// The plate placed for a view whose clip range is `near` to `far`
/// ([`weather_place::place`], kind 3, then the state function's result and
/// [`weather_quad::quad`]); `None` when the guest's placement refuses it,
/// as it draws nothing then either.
pub fn placed(plate: &WeatherPlate, near: f32, far: f32) -> Option<Placed> {
    let range = weather_place::place(weather_place::Input {
        kind: 3,
        near: plate.extent[0],
        far: plate.extent[1],
        flags: [false, false, true],
        scale: plate.scale,
    })?;
    let globals = weather_place::Globals { scale: plate.scale, limit: plate.limit, target: TARGET };
    let state = weather_place::kind3(&range, &weather_quad::colours(plate), false, true, globals);
    let result = state.result?;
    let Some(combiner) = PlateCombiner::of(&state.define) else {
        logging::error_once!(target: "native_render", "weather plate: the combiner definition is not kind3's shape; the plate draws nothing");
        return None;
    };
    let quad = weather_quad::quad(plate, result, near, far);
    let mut vertices = Vec::with_capacity(4 * STRIDE as usize);
    for v in &quad.vertices {
        for f in v.position.iter().chain(v.layers.iter().flatten()) {
            vertices.extend_from_slice(&f.to_le_bytes());
        }
    }
    let [left, top, right, bottom] = plate.window.map(|v| f32::from(v) - 0.5);
    // Strip order: top left first, bottom right last.
    let (first, last) = (&quad.vertices[0], &quad.vertices[3]);
    let mut finite = true;
    let layers = std::array::from_fn(|i| {
        let (l, f) = layer(first.layers[i], last.layers[i], [quad.constants[i][0], quad.constants[i][1]]);
        finite &= f;
        l
    });
    Some(Placed { vertices, window: [left, top, right, bottom], layers, tint: plate.tint, w: quad.w, depth: result, combiner, finite })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plate(player: u8, scroll_x: f32) -> WeatherPlate {
        WeatherPlate {
            element: 0,
            player,
            window: [10, 20, 650, 500],
            bitmaps: [0xe600_0001, 0xe600_0002, 0xe600_0003],
            layer_scale: [1.0; 3],
            scroll: [[scroll_x, 0.5]; 3],
            extent: [1.0, 1.0],
            size: [1.0; 3],
            tint: [1.0, 0.5, 0.25],
            fill: [0.0; 3],
            scale: 1.0,
            limit: 0.0,
        }
    }

    #[test]
    fn a_weather_plate_tests_against_scene_depth() {
        let p = plan(&plate(0, 0.0));
        assert!(p.depth_greater);
        assert_eq!(p.corners, [[9.5, 19.5], [649.5, 19.5], [649.5, 499.5], [9.5, 499.5]]);
        assert_eq!(p.layers.map(|l| l.bitmap), [0xe600_0001, 0xe600_0002, 0xe600_0003]);
        assert_eq!(p.tint, [1.0, 0.5, 0.25]);
        assert_eq!(WeatherPlate::SLOT.number(), Some(9));
    }

    #[test]
    fn a_plate_scrolls_per_player() {
        let (a, b) = (plan(&plate(0, 0.25)), plan(&plate(1, 8.0)));
        assert_eq!(a.layers[2].scroll, [0.25, 0.5]);
        assert_eq!(b.layers[0].scroll, [8.0, 0.5]);
        assert_ne!(a.layers, b.layers);
    }

    /// A scroll that has grown past a float's fraction is drawn as the
    /// same texels, near 0: the corners' coordinates stay apart.
    #[test]
    fn a_plates_scroll_is_taken_into_one_wrap() {
        let mut p = plate(0, 8_388_609.0);
        p.extent = [1.0, 4.0];
        p.scroll[1] = [-3.75, 1.0e30];
        p.scroll[2] = [f32::NAN, f32::INFINITY];
        let placed = placed(&p, 0.0625, 1024.0).unwrap();
        // Size 1: the centre is 0, so a layer's offset is its scroll.
        assert_eq!(placed.layers[0], [0.0, 0.5, 1.0, 1.0], "past 2^23 a float holds no fraction");
        assert_eq!(placed.layers[1], [0.25, 0.0, 1.0, 1.0]);
        assert_eq!(placed.layers[2], [0.0; 4], "not finite: 0");
        assert!(!placed.finite);
        for s in placed.layers.iter().flat_map(|l| &l[..2]) {
            assert!((0.0..1.0).contains(s), "{s}");
        }
        assert_eq!(wrapped(-1e-9), 0.0, "never 1.0");
        assert_eq!(wrapped(2.5), 0.5);
    }

    #[test]
    fn a_placed_plate_is_a_strip_of_four_vertices() {
        let mut p = plate(0, 0.25);
        p.extent = [1.0, 4.0];
        let placed = placed(&p, 0.0625, 1024.0).unwrap();
        assert_eq!(placed.vertices.len(), 4 * STRIDE as usize);
        assert_eq!(placed.window, [9.5, 19.5, 649.5, 499.5]);
        assert_eq!(placed.layers[1], [0.25, 0.5, 1.0, 1.0]);
        assert!(placed.finite);
        assert!(placed.w > 0.0);
        // Scale 1, limit 0: the sheet stands at the near end, and its W is
        // that depth over the far plane in depth units.
        assert_eq!(placed.depth, 1.0);
        assert!((placed.w - placed.depth / 1024.0 * weather_quad::DEPTH_SCALE).abs() <= 1.0);
        // A far end nearer than the near end is refused.
        p.extent = [2.0, 1.0];
        assert_eq!(super::placed(&p, 0.0625, 1024.0), None);
    }

    /// Corners at the largest floats keep a finite centre and half span
    /// (their span, `2 * f32::MAX`, is not a float); one not finite is 0.
    #[test]
    fn a_layers_half_span_is_finite_for_any_finite_corners() {
        let (l, finite) = layer([-f32::MAX, -3.0], [f32::MAX, 5.0], [0.25, 1e-43]);
        assert!(finite);
        assert_eq!(l, [0.25, 0.0, f32::MAX, 4.0], "1e-43 past 1.0 is below its last bit");
        assert_eq!(layer([-2.0, -2.0], [2.0, 2.0], [-0.75, 7.5]), ([0.25, 0.5, 2.0, 2.0], true));
        assert_eq!(layer([f32::INFINITY, 0.0], [1.0, 1.0], [0.0; 2]), ([0.0, 0.5, 0.0, 0.5], false));
    }
}
