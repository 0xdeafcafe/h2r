//! Drawing one: a model's triangles from the front and a little above, lit
//! from over the left shoulder, on nothing. All on the CPU: a worker draws
//! them while the level is played with.

use scenario_edit::geometry::{cross, dot, normalize, sub};
use scenario_edit::native_view::preview;
use scenario_edit::scene::Image;

use crate::app::map_pack::Picture;
use crate::app::model_view::project;
use crate::app::model_view::raster::Canvas;
use crate::app::pose::Angle;

/// A picture's size: a pane's card at a scale of 2.
pub(super) const SIZE: [u32; 2] = [176, 104];
/// The size of one that is looked at alone: the command pane's.
pub(super) const LARGE: [u32; 2] = [336, 199];
/// A ground material's side.
pub(super) const SQUARE: u32 = 64;
/// Drawn this many times larger each way, and averaged down.
const FINER: u32 = 2;
/// How much of the picture's half-height a thing fills.
const FILL: f32 = 0.92;
/// Alpha under this is a hole.
const CUT: u8 = 128;
/// What has no picture of its own.
const PLAIN: [f32; 3] = [0.55, 0.55, 0.55];
/// How bright what the light does not reach is.
const SHADE: f32 = 0.5;

/// A picture to lay on triangles, at every smaller size.
pub(super) struct Skin {
    sizes: Vec<Image>,
    /// Its alpha is what is cut out of it.
    pub(super) holes: bool,
}

impl Skin {
    /// `may_cut`: whether its alpha may mean holes. The same alpha is how
    /// much a crate shines.
    pub(super) fn new(width: u32, height: u32, rgba: Vec<u8>, may_cut: bool) -> Option<Skin> {
        if width == 0 || height == 0 || rgba.len() != (width * height * 4) as usize {
            return None;
        }
        let mut image = Image { width, height, rgba };
        lift(&mut image);
        let holes = may_cut && cut_out(&image.rgba);
        if holes {
            image.stretch_alpha();
        }
        Some(Skin { sizes: image.mip_chain(), holes })
    }

    /// The size with about one texel to a pixel, for a triangle that has
    /// `texels` of the whole picture over `pixels`.
    fn size(&self, texels: f32, pixels: f32) -> &Image {
        let level = (0.5 * (texels / pixels.max(1e-3)).max(1.0).log2()).round() as usize;
        &self.sizes[level.min(self.sizes.len() - 1)]
    }
}

/// Whether alpha is all or nothing, as round leaves, and some of each. All is
/// the most the picture has.
fn cut_out(rgba: &[u8]) -> bool {
    let alpha = || rgba.as_chunks::<4>().0.iter().map(|p| u32::from(p[3]));
    let most = alpha().max().unwrap_or(0);
    let all = alpha().count().max(1) as f32;
    let clear = alpha().filter(|a| a * 4 < most).count() as f32 / all;
    let solid = alpha().filter(|a| a * 4 > most * 3).count() as f32 / all;
    clear > 0.04 && solid > 0.04 && clear + solid > 0.6
}

/// Brightens a dark picture as the level's own is with no lightmap.
fn lift(image: &mut Image) {
    let by = image.lift_factor();
    if by <= 1.0 {
        return;
    }
    let table: [u8; 256] = std::array::from_fn(|c| {
        let light = (c as f32 / 255.0).powf(2.2) * by;
        (255.0 * light.min(1.0).powf(1.0 / 2.2)) as u8
    });
    for p in image.rgba.as_chunks_mut::<4>().0 {
        for c in &mut p[..3] {
            *c = table[usize::from(*c)];
        }
    }
}

/// A triangle to draw.
pub(super) struct Tri {
    pub(super) at: [[f32; 3]; 3],
    pub(super) uv: [[f32; 2]; 3],
    /// Into the skins; plain when there is none there.
    pub(super) skin: usize,
}

/// The things' picture of `tris`, `out` large.
pub(super) fn thing(tris: &[Tri], skins: &[Option<Skin>], out: [u32; 2]) -> Result<Picture, String> {
    let corners = || tris.iter().flat_map(|t| t.at).filter(|p| p.iter().all(|v| v.is_finite()));
    let end = |start: f32, pick: fn(f32, f32) -> f32| corners().fold([start; 3], |a, p| std::array::from_fn(|k| pick(a[k], p[k])));
    let (low, high) = (end(f32::INFINITY, f32::min), end(f32::NEG_INFINITY, f32::max));
    if low[0] > high[0] {
        return Err("it has no triangles".into());
    }
    let size = out.map(|s| s * FINER);
    let [w, h] = size.map(|s| s as f32);
    let (yaw, pitch) = Angle::ThreeQuarter.yaw_pitch();
    let camera = preview::framing_fill((low, high), yaw, pitch, size, FILL);
    let [forward, right, up] = camera.basis();
    let sun = normalize(std::array::from_fn(|k| 0.75 * up[k] - 0.45 * right[k] - 0.5 * forward[k]));
    let mut canvas = Canvas::over(size, vec![0; (size[0] * size[1] * 4) as usize]);
    for tri in tris {
        let seen = tri.at.map(|p| project(&camera, w / h, p).map(|([u, v], d)| [u * w, v * h, d]));
        let [Some(a), Some(b), Some(c)] = seen else { continue };
        let mut n = normalize(cross(sub(tri.at[1], tri.at[0]), sub(tri.at[2], tri.at[0])));
        // Either side is drawn, lit as the one that is seen.
        if dot(n, sub(tri.at[0], camera.eye())) > 0.0 {
            n = n.map(|v| -v);
        }
        let light = SHADE + (1.0 - SHADE) * dot(n, sun).max(0.0);
        let light = if light.is_finite() { light } else { SHADE };
        let paint = |c: [f32; 3]| c.map(|c| (c * light * 255.0).round().clamp(0.0, 255.0) as u8);
        let Some(skin) = skins.get(tri.skin).and_then(Option::as_ref) else {
            canvas.triangle([a, b, c], paint(PLAIN));
            continue;
        };
        let double = |p: [[f32; 2]; 3]| ((p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[2][0] - p[0][0]) * (p[1][1] - p[0][1])).abs();
        let whole = &skin.sizes[0];
        let texels = double(tri.uv) * whole.width as f32 * whole.height as f32;
        let image = skin.size(texels, double([a, b, c].map(|p| [p[0], p[1]])));
        canvas.triangle_cut([a, b, c], |weights| {
            let uv: [f32; 2] = std::array::from_fn(|k| (0..3).map(|i| weights[i] * tri.uv[i][k]).sum());
            let [r, g, b, alpha] = texel(image, uv);
            (!skin.holes || alpha >= CUT).then(|| paint([r, g, b].map(|c| f32::from(c) / 255.0)))
        });
    }
    if canvas.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
        return Err("nothing of it draws".into());
    }
    let large = Picture { width: canvas.width, height: canvas.height, rgba: canvas.rgba };
    Ok(resized(&large, out))
}

/// The texel at `uv`, the picture repeating.
fn texel(image: &Image, uv: [f32; 2]) -> [u8; 4] {
    let along = |t: f32, n: u32| (((t - t.floor()) * n as f32) as u32).min(n - 1);
    let (x, y) = (along(uv[0], image.width), along(uv[1], image.height));
    let at = ((y * image.width + x) * 4) as usize;
    image.rgba.get(at..).and_then(|p| p.first_chunk()).copied().unwrap_or([0; 4])
}

/// What has no model but a picture of its own, whole: a decal, or the sheet
/// a ground cover's sprites are cut from. `room` large.
pub(super) fn sheet(width: u32, height: u32, rgba: Vec<u8>, room: [u32; 2]) -> Result<Picture, String> {
    let skin = Skin::new(width, height, rgba, true).ok_or("its picture does not read")?;
    let holes = skin.holes;
    let Some(Image { width, height, mut rgba }) = skin.sizes.into_iter().next() else { return Err("its picture is empty".into()) };
    if !holes {
        opaque(&mut rgba);
    }
    let by = (room[0] as f32 / width as f32).min(room[1] as f32 / height as f32);
    let fits = [width, height].map(|s| ((s as f32 * by).round() as u32).max(1));
    let small = resized(&Picture { width, height, rgba }, fits);
    let mut out = Picture { width: room[0], height: room[1], rgba: vec![0; (room[0] * room[1] * 4) as usize] };
    let [x, y] = [0, 1].map(|k| (room[k] - fits[k].min(room[k])) / 2);
    for (row, line) in small.rgba.chunks_exact((fits[0] * 4) as usize).take(room[1] as usize).enumerate() {
        let at = (((y + row as u32) * room[0] + x) * 4) as usize;
        out.rgba[at..at + line.len()].copy_from_slice(line);
    }
    Ok(out)
}

/// A square of ground from near: a quarter of what repeats.
pub(super) fn ground(width: u32, height: u32, rgba: &[u8]) -> Result<Picture, String> {
    let side = width.min(height) / 2;
    if side == 0 || rgba.len() != (width * height * 4) as usize {
        return Err("its picture does not read".into());
    }
    let rows = rgba.chunks_exact((width * 4) as usize).take(side as usize);
    let mut near = Image { width: side, height: side, rgba: rows.flat_map(|row| &row[..(side * 4) as usize]).copied().collect() };
    lift(&mut near);
    opaque(&mut near.rgba);
    Ok(resized(&Picture { width: side, height: side, rgba: near.rgba }, [SQUARE; 2]))
}

fn opaque(rgba: &mut [u8]) {
    for p in rgba.as_chunks_mut::<4>().0 {
        p[3] = 255;
    }
}

/// `from` at another size: each pixel the mean of what it covers, what is
/// clear left out of its colour.
fn resized(from: &Picture, [w, h]: [u32; 2]) -> Picture {
    let span = |i: u32, to: u32, of: u32| {
        let a = (u64::from(i) * u64::from(of) / u64::from(to)) as u32;
        let b = (u64::from(i + 1) * u64::from(of)).div_ceil(u64::from(to)) as u32;
        a..b.clamp(a + 1, of.max(a + 1))
    };
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (mut sum, mut alpha, mut n) = ([0u32; 3], 0u32, 0u32);
            for sy in span(y, h, from.height) {
                for sx in span(x, w, from.width) {
                    let at = ((sy * from.width + sx) * 4) as usize;
                    let Some(&[r, g, b, a]) = from.rgba.get(at..).and_then(|p| p.first_chunk()) else { continue };
                    for (sum, c) in sum.iter_mut().zip([r, g, b]) {
                        *sum += u32::from(c) * u32::from(a);
                    }
                    (alpha, n) = (alpha + u32::from(a), n + 1);
                }
            }
            rgba.extend(sum.map(|s| ((s + alpha / 2) / alpha.max(1)) as u8));
            rgba.push((alpha / n.max(1)) as u8);
        }
    }
    Picture { width: w, height: h, rgba }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dots(width: u32, height: u32, of: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).flat_map(|(x, y)| of(x, y)).collect()
    }

    fn pixel(p: &Picture, x: u32, y: u32) -> [u8; 4] {
        *p.rgba[((y * p.width + x) * 4) as usize..].first_chunk().unwrap()
    }

    /// A square standing at `x`, across y and up z, seen from +x.
    fn wall(x: f32, skin: usize) -> [Tri; 2] {
        let at = |u: f32, v: f32| ([x, u * 2.0 - 1.0, 1.0 - v * 2.0], [u, v]);
        [[at(0.0, 0.0), at(1.0, 0.0), at(1.0, 1.0)], [at(0.0, 0.0), at(1.0, 1.0), at(0.0, 1.0)]]
            .map(|c| Tri { at: c.map(|(p, _)| p), uv: c.map(|(_, t)| t), skin })
    }

    #[test]
    fn a_thing_stands_in_the_middle_of_nothing() {
        let p = thing(&wall(0.0, 0), &[], LARGE).unwrap();
        assert_eq!(([p.width, p.height], pixel(&p, LARGE[0] / 2, LARGE[1] / 2)[3]), (LARGE, 255));
        let p = thing(&wall(0.0, 0), &[], SIZE).unwrap();
        assert_eq!([p.width, p.height], SIZE);
        assert_eq!(pixel(&p, 0, 0), [0; 4], "the ground of the picture is clear");
        let [r, g, b, a] = pixel(&p, SIZE[0] / 2, SIZE[1] / 2);
        assert_eq!((r == g && g == b, a), (true, 255), "and it is plain with no picture of its own");
        assert!(thing(&[], &[], SIZE).is_err());
    }

    #[test]
    fn leaves_are_cut_out_and_a_shiny_crate_is_not() {
        // Half of the picture is a hole, or half of the crate is dull.
        let picture = || dots(32, 32, |_, y| if y < 16 { [200, 40, 40, 0] } else { [200, 40, 40, 255] });
        let leaves = Skin::new(32, 32, picture(), true).unwrap();
        let crate_ = Skin::new(32, 32, picture(), false).unwrap();
        assert_eq!((leaves.holes, crate_.holes), (true, false));
        let drawn = |skin| {
            let p = thing(&wall(0.0, 0), &[Some(skin)], SIZE).unwrap();
            p.rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 0).count() as f32
        };
        let (some, all) = (drawn(leaves), drawn(crate_));
        assert!((0.4..0.6).contains(&(some / all)), "{some} of {all}");
        let soft = dots(32, 32, |x, _| [90, 90, 90, (x * 8) as u8]);
        assert!(!Skin::new(32, 32, soft, true).unwrap().holes, "a slow fade is no edge");
    }

    #[test]
    fn a_sheet_fits_whole_and_ground_fills_its_square() {
        let red = dots(8, 32, |_, _| [220, 60, 60, 255]);
        let p = sheet(8, 32, red.clone(), SIZE).unwrap();
        assert_eq!([p.width, p.height], SIZE);
        assert_eq!((pixel(&p, 4, 50)[3], pixel(&p, SIZE[0] / 2, 1)[3]), (0, 255), "tall, so clear at its sides");
        let p = ground(8, 32, &red).unwrap();
        assert_eq!([p.width, p.height], [SQUARE; 2]);
        assert!(p.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        assert!(sheet(8, 32, vec![0; 3], SIZE).is_err() && ground(0, 0, &[]).is_err());
    }

    #[test]
    fn what_is_clear_does_not_darken_an_edge() {
        let from = Picture { width: 2, height: 1, rgba: vec![200, 100, 50, 255, 0, 0, 0, 0] };
        assert_eq!(resized(&from, [1, 1]).rgba, [200, 100, 50, 127]);
        let wide = resized(&from, [4, 1]);
        assert_eq!((pixel(&wide, 0, 0), pixel(&wide, 3, 0)), ([200, 100, 50, 255], [0; 4]));
    }
}
