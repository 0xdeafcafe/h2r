//! The 3D sky's bodies wear the painted parts as the retail sky draws them
//! (docs/engine/native-render/notes/2026-12-07-3d-sky.md, "3b. The painted
//! art on the bodies"). Under the 3D sky the sky draw leaves the painted
//! ring, planet and moon parts out (`sky_bodies::hidden_parts`), and the
//! bodies draw them in place: the part's own triangles, in the order the
//! retail sky drew them, each with its own texture coordinates, its part's
//! picture, combiner tint ([`Look`]) and blend. Nothing is resampled or
//! filled in: a body is as sharp as the original, its soft painted edges
//! are the picture's, and it ends where its triangles end.
//!
//! The triangles are the sky model's, about the eye, so a body's card
//! always faces the eye. A body moved in Studio or turned by the moon's
//! orbit is drawn by taking each ray back to the view the part was
//! painted from ([`authored_ray`]) and meeting the part's triangles there:
//!
//! | Body | Ray taken back by | Reach (a cheap test before the triangles, [`in_reach`]) |
//! |---|---|---|
//! | Ring | the rotation from the body's frame (centre direction, axis) to the painted ring's | within [`Part::margin`] half-widths of the painted ring's middle, measured over the part's triangles ([`ring_reach`]) |
//! | Planet, moon | the gnomonic plane of the body's view frame ([`Placed::view_frame`]), scaled by the body's angular size over the part's ([`view_scale`]), laid on the part's own frame | within [`Part::margin`] angular radii of the painted disc's centre, out to the card's farthest corner |
//!
//! At the authored pose the map is the identity, so the part draws as the
//! retail sky drew it. The closed forms of the body ([`Placed::hit`]) give
//! the distance, the normal and the light, not the picture.
//!
//! Parts are offered by the sky's load (`game-render`
//! `native_objects_glue/sky.rs`) with their whole identity (the map load,
//! the sky model, section and part, the shader's whole tag name;
//! [`Origin`], [`normal`]) and found by a body's `source` among the camera's
//! sky's parts only ([`select`]); a map's load clears the last map's
//! ([`begin_map`]). A part is read at its offer ([`prepare`]: its survey,
//! body and reach) and built (upscaled, mips, ring band, phase albedo) when
//! a body wears it. A body is in force only while its part is offered
//! (`sky_bodies::set_bodies`), so a body with none is not drawn and its
//! original part is not hidden.

use std::sync::{Arc, Mutex};

use sky_light::preset::SkyPreset;
use sky_light::sky3d::{self, BodyKind, MAX_BODIES, SurveyPart};

use crate::sky_bodies::{self, Placed};
use crate::{sky_phase, sky_ring};

/// A sphere's reach is at least this many angular radii from its centre,
/// so the painted card's soft edge past the traced limb is drawn too;
/// further where its card reaches further ([`Part::margin`]).
pub const SPHERE_MARGIN: f32 = 1.25;
/// The most a sphere's reach is, angular radii: a card larger than this
/// about its disc is cut there.
pub const SPHERE_MARGIN_MAX: f32 = 4.0;
/// The ring's reach is at least this many half-widths either side of the
/// band's middle ([`Part::margin`]).
pub const RING_MARGIN: f32 = 1.0;
/// The most a ring's reach is, half-widths: a part reaching further from
/// the band's middle is cut there.
pub const RING_MARGIN_MAX: f32 = 8.0;

/// A sky part's picture as the sky draws it: its triangles' corners, three
/// a triangle (position in the sky model, about the eye; base map
/// coordinate), and its base map, RGBA8, rows down from `v = 0`,
/// coordinates wrapping.
pub struct Picture<'a> {
    pub corners: &'a [([f32; 3], [f32; 2])],
    pub rgba: &'a [u8],
    pub width: u32,
    pub height: u32,
}

/// The part's own combiner terms for its picture: what its pixel shader
/// does with the sampled picture `p` (`sky_one_alpha_env`'s stage 0 and
/// final combiner: `t3 = p * tint`, colour `t3.rgb * t3.a`, alpha `t3.a`,
/// drawn `one`, one minus source alpha). Its stage-2 environment term
/// adds nothing where its images are the additive defaults (every
/// Coagulation sky part); a part whose term would add is a named gap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// The picture stage's combiner constant (`c1` of stage 0), rgba.
    pub tint: [f32; 4],
}

impl Default for Look {
    fn default() -> Self {
        Self { tint: [1.0; 4] }
    }
}

/// One painted part, ready for its body: the frame of its own body, its
/// triangles in draw order, its picture with its levels, and its combiner
/// terms.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub frame: Placed,
    /// Each triangle's corners (sky model positions) and base map
    /// coordinates, in the order the sky drew them.
    pub triangles: Vec<([[f32; 3]; 3], [[f32; 2]; 3])>,
    /// The picture, RGBA8 as the bitmap stores it, level 0 first, each
    /// level half the last.
    pub levels: Vec<Vec<u8>>,
    pub size: (u32, u32),
    pub look: Look,
    /// How far the part reaches from its body's middle, for [`in_reach`]: a
    /// sphere's, angular radii from its centre (the body read from the drawn
    /// texels, `sky3d::part_body`): its card's farthest corner, at least
    /// [`SPHERE_MARGIN`], at most [`SPHERE_MARGIN_MAX`]. The drawn texels of
    /// a half-lit moon are its lit side, so its body sits off the painted
    /// disc's middle and the faint dark side reaches past 1.25 radii; a
    /// fixed reach cut it. A ring's, half-widths from its middle
    /// ([`ring_reach`]).
    pub margin: f32,
    /// What the survey reads of the part (`sky3d::bodies_from_survey`):
    /// kept so a game with no saved environment reads its own bodies
    /// ([`surveyed`]).
    pub survey: SurveyPart,
    /// A ring's art carried all round the arch ([`sky_ring::build`]): the
    /// unrolled strip, its tile and the width table. `None` for a sphere, or
    /// a ring whose art holds no solid run to tile (the part draws as its
    /// triangles alone).
    pub band: Option<Arc<sky_ring::RingBand>>,
    /// A moon painted with a phase, made whole ([`sky_phase::build`]): its
    /// albedo, lit live like the planet. `None` for a ring, a planet or a
    /// full moon.
    pub phase: Option<Arc<sky_phase::Phase>>,
}

/// The part whose shader is `shader`, from its `picture` and `look`: `Err`
/// naming why when its name reads as no body (`sky3d::part_kind`), its
/// picture is empty or draws nothing, or no triangle lands on its body.
pub fn part(shader: &str, picture: &Picture<'_>, look: Look) -> Result<Part, String> {
    prepare(shader, picture, look).map(Prepared::build)
}

/// A part read from its picture and triangles but not yet built: what the
/// survey and the replacement set need ([`Prepared::survey`], the body and
/// its reach) without the upscaled picture, its mips, a ring's band or a
/// phase's albedo ([`Prepared::build`]), which cost hundreds of megabytes of
/// scratch at 2048 squared and are only wanted once a body wears the part
/// under the 3D sky.
#[derive(Clone, Debug)]
pub struct Prepared {
    shader: String,
    kind: BodyKind,
    /// The picture as the part draws it (as authored, or its light as its
    /// alpha), RGBA8, `size`.
    rgba: Vec<u8>,
    size: (u32, u32),
    look: Look,
    frame: Placed,
    triangles: Vec<([[f32; 3]; 3], [[f32; 2]; 3])>,
    margin: f32,
    survey: SurveyPart,
}

impl Prepared {
    /// What the survey reads of the part.
    pub fn survey(&self) -> &SurveyPart {
        &self.survey
    }

    /// The part with the bitmap its picture is read from named (the tag
    /// path, `SurveyPart::bitmap`): the identity a preset's `bitmap` is
    /// checked against.
    pub fn with_bitmap(mut self, bitmap: Option<String>) -> Self {
        self.survey.bitmap = bitmap;
        self
    }

    /// The part's own body.
    pub fn frame(&self) -> &Placed {
        &self.frame
    }

    /// The part built: upscaled, its levels, a ring's band, a moon's phase.
    pub fn build(self) -> Part {
        let Prepared { shader, kind, rgba, size: (w, h), look, frame: body, triangles, margin, survey } = self;
        let (big, bw, bh) = upscale(&rgba, w, h);
        let levels = chain(big, bw, bh);
        let band = body.ring.then(|| sky_ring::build(&body, &triangles, &|st| bilinear(&levels[0], (bw, bh), look.tint, st))).flatten().map(Arc::new);
        if body.ring && band.is_none() {
            logging::warn!(target: "native_render", "3D sky: the ring part {shader} holds no solid run of art to carry round the arch; it draws its own triangles alone");
        }
        let phase = (kind != BodyKind::Ring).then(|| sky_phase::build(&body, &triangles, &levels[0], (bw, bh))).flatten().map(Arc::new);
        if phase.is_some() {
            logging::info!(target: "native_render", "3D sky: the {kind:?} {shader} is painted with a phase; its albedo is mirrored across the painted terminator and lit live");
        }
        Part { frame: body, triangles, levels, size: (bw, bh), look, margin, survey, band, phase }
    }
}

/// What the survey and the replacement set read of the part whose shader is
/// `shader` ([`part`] without the build): the same refusals.
pub fn prepare(shader: &str, picture: &Picture<'_>, look: Look) -> Result<Prepared, String> {
    let kind = sky3d::part_kind(shader).ok_or_else(|| format!("{shader}: not named for a ring, planet or moon"))?;
    let (w, h) = (picture.width, picture.height);
    if w == 0 || h == 0 || picture.rgba.len() < (w * h * 4) as usize || picture.corners.len() < 3 {
        return Err(format!("{shader}: no picture or no triangles"));
    }
    let directions: Vec<([f32; 3], [f32; 2])> = picture.corners.iter().map(|&(p, uv)| (unit(p), uv)).collect();
    // The picture as it draws, and the picture the survey reads where it is
    // drawn: the same unless the art is too faint for the survey's opacity
    // threshold.
    let mut rgba: std::borrow::Cow<'_, [u8]> = std::borrow::Cow::Borrowed(&picture.rgba[..(w * h * 4) as usize]);
    let mut seen: std::borrow::Cow<'_, [u8]> = std::borrow::Cow::Borrowed(&picture.rgba[..(w * h * 4) as usize]);
    let mut drawn = sky3d::drawn_directions(&directions, &seen, w, h);
    if drawn.is_empty()
        && let Some(relative) = sky3d::alpha_relative(&rgba)
    {
        // A translucent part (Sanctuary's `ring_afternoon` over
        // `ring_cloudy`: no texel over alpha 126): the survey reads its
        // arch at its own opacity; it displays at its authored alpha.
        let from_opacity = sky3d::drawn_directions(&directions, &relative, w, h);
        if !from_opacity.is_empty() {
            logging::info!(target: "native_render", "3D sky: {shader}'s picture is translucent throughout; it is read at its own opacity and drawn at its authored alpha");
            seen = std::borrow::Cow::Owned(relative);
            drawn = from_opacity;
        }
    }
    if drawn.is_empty()
        && let Some(lit) = sky3d::alpha_from_light(&rgba)
    {
        // An additive part's bitmap holds its drawing in colour and leaves
        // its alpha clear: its light is its alpha, as the sky's combiner
        // adds it.
        let from_light = sky3d::drawn_directions(&directions, &lit, w, h);
        if !from_light.is_empty() {
            logging::info!(target: "native_render", "3D sky: {shader}'s picture holds its drawing in colour with no alpha; its brightness is its alpha");
            rgba = std::borrow::Cow::Owned(lit.clone());
            seen = std::borrow::Cow::Owned(lit);
            drawn = from_light;
        }
    }
    if drawn.is_empty() {
        return Err(format!("{shader}: its picture draws nothing"));
    }
    let (colour, coverage) = sky3d::picture_stats(&seen);
    let survey = SurveyPart { shader: shader.to_owned(), directions: directions.iter().map(|c| c.0).collect(), colour, coverage, drawn, bitmap: None };
    let body = Placed::of(&sky3d::part_body(&survey, kind));
    let triangles: Vec<([[f32; 3]; 3], [[f32; 2]; 3])> =
        picture.corners.chunks_exact(3).map(|t| ([t[0].0, t[1].0, t[2].0], [t[0].1, t[1].1, t[2].1])).collect();
    let margin = if body.ring {
        ring_reach(&body, &triangles).ok_or_else(|| format!("{shader}: none of its triangles lands on its body"))?
    } else {
        card_reach(&body, &directions)
    };
    Ok(Prepared { shader: shader.to_owned(), kind, rgba: rgba.into_owned(), size: (w, h), look, frame: body, triangles, margin, survey })
}

/// The picture's level 0 at base map coordinate `st`, bilinear with the
/// coordinates wrapping, through the combiner tint: straight rgba, 0 to 1.
fn bilinear(level0: &[u8], (w, h): (u32, u32), tint: [f32; 4], st: [f32; 2]) -> [f32; 4] {
    let (x, y) = (st[0] * w as f32 - 0.5, st[1] * h as f32 - 0.5);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let texel = |ix: f32, iy: f32| -> [f32; 4] {
        let (ix, iy) = ((ix as i64).rem_euclid(i64::from(w)) as usize, (iy as i64).rem_euclid(i64::from(h)) as usize);
        let t = &level0[(iy * w as usize + ix) * 4..][..4];
        std::array::from_fn(|c| f32::from(t[c]) / 255.0)
    };
    let (a, b, c, d) = (texel(x0, y0), texel(x0 + 1.0, y0), texel(x0, y0 + 1.0), texel(x0 + 1.0, y0 + 1.0));
    std::array::from_fn(|k| {
        let v = (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy;
        (v * tint[k]).clamp(0.0, 1.0)
    })
}

/// How far sphere `body`'s card reaches ([`Part::margin`]): its farthest
/// corner on the gnomonic plane about the body's centre, in angular radii,
/// with a fiftieth to spare.
fn card_reach(body: &Placed, corners: &[([f32; 3], [f32; 2])]) -> f32 {
    let c = unit(body.centre);
    let [u, v] = sky_bodies::sphere_frame(c);
    let extent = sphere_extent(body, 1.0);
    let mut far = 0.0f32;
    for &(d, _) in corners {
        // A corner behind the plane: the card is wider than any reach.
        let z = dot(d, c);
        if z <= 1e-4 {
            return SPHERE_MARGIN_MAX;
        }
        let (x, y) = (dot(d, u) / z / extent, dot(d, v) / z / extent);
        far = far.max((x * x + y * y).sqrt());
    }
    (far * 1.02).clamp(SPHERE_MARGIN, SPHERE_MARGIN_MAX)
}

/// How far ring `body`'s triangles reach from its middle ([`Part::margin`]),
/// half-widths: the farthest of a grid over each triangle (the mapping
/// curves, so the corners alone can miss a bulge), with a fiftieth to spare,
/// within [`RING_MARGIN`]..[`RING_MARGIN_MAX`]. `None` when no point of any
/// triangle meets the ring's cylinder.
pub fn ring_reach(body: &Placed, triangles: &[([[f32; 3]; 3], [[f32; 2]; 3])]) -> Option<f32> {
    const N: usize = 6;
    let mut far: Option<f32> = None;
    for (p, _) in triangles {
        for i in 0..=N {
            for j in 0..=N - i {
                let (a, b) = (i as f32 / N as f32, j as f32 / N as f32);
                let d = unit([0, 1, 2].map(|k| p[0][k] * (1.0 - a - b) + p[1][k] * a + p[2][k] * b));
                if let Some(across) = ring_across(body, d) {
                    far = Some(far.unwrap_or(0.0).max(across.abs()));
                }
            }
        }
    }
    far.map(|f| (f * 1.02).clamp(RING_MARGIN, RING_MARGIN_MAX))
}

/// How many half-widths off ring `b`'s middle the unit ray `d` from the
/// eye meets its cylinder's far side (the eye is on the cylinder: the far
/// root of `|(t d - C)_perp| = R`); `None` where it meets none.
pub fn ring_across(b: &Placed, d: [f32; 3]) -> Option<f32> {
    let dp = sub(d, scale(b.axis, dot(d, b.axis)));
    let dd = dot(dp, dp);
    if dd < 1e-9 {
        return None;
    }
    let t = 2.0 * dot(dp, b.centre) / dd;
    if t <= 0.0 {
        return None;
    }
    let q = sub(scale(d, t), b.centre);
    Some(dot(q, b.axis) / b.half_width.max(1e-9))
}

/// A sphere's gnomonic half-extent: `tan` of its angular radius at the
/// authored hour, times a reach of `margin` radii ([`Part::margin`]).
pub fn sphere_extent(b: &Placed, margin: f32) -> f32 {
    b.radius / (b.reach * b.reach - b.radius * b.radius).max(1e-12).sqrt() * margin
}

/// How much larger sphere `b` looks now than its `part`'s body did when it
/// was painted (the ratio of their gnomonic extents): 1 for a body as
/// authored, so the card is drawn as painted; the card follows the body as
/// the moon's orbit changes its distance or Studio resizes it.
pub fn view_scale(b: &Placed, part: &Placed) -> f32 {
    let now = b.radius / (dot(b.centre, b.centre) - b.radius * b.radius).max(1e-12).sqrt();
    now / sphere_extent(part, 1.0).max(1e-9)
}

/// The ray the part was painted along that shows where unit `d` meets body
/// `b` now, `part` the body the part was painted for ([`Part::frame`]): the
/// ring turned from `b`'s frame to the part's; a sphere's point on the
/// gnomonic plane of its view frame ([`Placed::view_frame`]) scaled by
/// [`view_scale`] and laid on the part's own frame. `None` behind a sphere's
/// plane. The shader's `paint_ray`.
pub fn authored_ray(b: &Placed, part: &Placed, d: [f32; 3]) -> Option<[f32; 3]> {
    if b.ring {
        let e1 = unit(b.centre);
        let e2 = cross(b.axis, e1);
        let p1 = unit(part.centre);
        let p2 = cross(part.axis, p1);
        let at = |k: usize| p1[k] * dot(d, e1) + part.axis[k] * dot(d, b.axis) + p2[k] * dot(d, e2);
        return Some(unit([at(0), at(1), at(2)]));
    }
    let [u, v] = b.view_frame();
    let z = dot(d, cross(u, v));
    if z <= 1e-4 {
        return None;
    }
    let k = view_scale(b, part);
    let (x, y) = (dot(d, u) / z / k, dot(d, v) / z / k);
    let [pu, pv] = part.frame;
    Some(unit(add(cross(pu, pv), add(scale(pu, x), scale(pv, y)))))
}

/// Whether painted ray `d` (a direction in the part's own sky model, as
/// [`authored_ray`] gives) is within `part`'s reach ([`Part::margin`]), so
/// the sky outside it skips the part's triangles. The shader's
/// `paint_reach`.
pub fn in_reach(part: &Part, d: [f32; 3]) -> bool {
    let b = &part.frame;
    if b.ring {
        return ring_across(b, d).is_some_and(|a| a.abs() <= part.margin);
    }
    let [pu, pv] = b.frame;
    let z = dot(d, cross(pu, pv));
    if z <= 1e-4 {
        return false;
    }
    let (x, y) = (dot(d, pu) / z, dot(d, pv) / z);
    (x * x + y * y).sqrt() <= sphere_extent(b, part.margin)
}

/// One of a part's triangles met by a ray, and the base map coordinate
/// there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// The triangle's index in [`Part::triangles`].
    pub triangle: usize,
    pub st: [f32; 2],
}

impl Part {
    /// The part's triangles that unit `d` from the eye passes through on
    /// body `b` (the body the part is drawn on), in draw order, each with
    /// the part's own base map coordinate there (perspective-correct). The
    /// shader's `paint_layer`, before the picture.
    pub fn hits(&self, b: &Placed, d: [f32; 3]) -> Vec<Hit> {
        let Some(ray) = authored_ray(b, &self.frame, d).filter(|r| in_reach(self, *r)) else { return Vec::new() };
        self.triangles
            .iter()
            .enumerate()
            .filter_map(|(triangle, (p, st))| {
                let (a, c) = through(ray, p[0], p[1], p[2])?;
                Some(Hit { triangle, st: [0, 1].map(|k| st[0][k] * (1.0 - a - c) + st[1][k] * a + st[2][k] * c) })
            })
            .collect()
    }

    /// The picture (level 0, nearest, wrapping) through the part's
    /// combiner tint at base map coordinate `st`: straight rgba, 0 to 1.
    pub fn texel(&self, st: [f32; 2]) -> [f32; 4] {
        let (w, h) = self.size;
        let x = ((st[0] * w as f32).floor() as i64).rem_euclid(i64::from(w)) as usize;
        let y = ((st[1] * h as f32).floor() as i64).rem_euclid(i64::from(h)) as usize;
        let texel = &self.levels[0][(y * w as usize + x) * 4..][..4];
        std::array::from_fn(|c| (f32::from(texel[c]) / 255.0 * self.look.tint[c]).clamp(0.0, 1.0))
    }
}

/// Whether unit `d` from the origin passes through triangle `a b c`, and
/// where: the barycentric weights of `b` and `c` (Moller-Trumbore, front
/// and back faces both). The shader's `paint_weights`.
pub fn through(d: [f32; 3], a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> Option<(f32, f32)> {
    let (e1, e2) = (sub(b, a), sub(c, a));
    let p = cross(d, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-12 {
        return None;
    }
    let s = scale(a, -1.0);
    let u = dot(s, p) / det;
    let q = cross(s, e1);
    let v = dot(d, q) / det;
    let t = dot(e2, q) / det;
    let eps = 1e-4;
    (u >= -eps && v >= -eps && u + v <= 1.0 + eps && t > 0.0).then_some((u, v))
}

/// The upscale's factor: at most this many times each way.
pub const UPSCALE: u32 = 4;
/// The upscale's cap on the long side, texels.
pub const UPSCALE_EDGE: u32 = 2048;
/// How strongly the picture's own finer detail is laid over the upscale,
/// of its local contrast.
const DETAIL: f32 = 0.12;

/// The part's picture `rgba` (`w` by `h`, wrapping) upscaled for the 3D
/// body: [`UPSCALE`] times each way, the long side at most
/// [`UPSCALE_EDGE`] (and never less than the picture). Classical and
/// deterministic, nothing learned or generated: Lanczos-3 on the
/// premultiplied picture, clamped to the four nearest source texels so an
/// edge stays sharp without ringing (as AMD's EASU does), then the
/// picture's own detail (its luminance less its 3x3 blur) an octave finer,
/// [`DETAIL`] strong, where the picture is drawn. The original sky never
/// reads it: it draws the retail bitmap.
pub fn upscale(rgba: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
    let f = UPSCALE.min(UPSCALE_EDGE / w.max(h).max(1)).max(1);
    if f == 1 {
        return (rgba.to_vec(), w, h);
    }
    let (wi, hi) = (w as i64, h as i64);
    let at = |x: i64, y: i64| ((y.rem_euclid(hi) * wi + x.rem_euclid(wi)) * 4) as usize;
    // Premultiplied, 0..1.
    let src: Vec<[f32; 4]> = (0..(w * h) as usize)
        .map(|i| {
            let a = f32::from(rgba[i * 4 + 3]) / 255.0;
            let c = |k: usize| f32::from(rgba[i * 4 + k]) / 255.0 * a;
            [c(0), c(1), c(2), a]
        })
        .collect();
    let px = |x: i64, y: i64| src[at(x, y) / 4];
    let lanczos = |x: f32| {
        if x.abs() < 1e-6 {
            1.0
        } else if x.abs() >= 3.0 {
            0.0
        } else {
            let p = std::f32::consts::PI * x;
            3.0 * p.sin() * (p / 3.0).sin() / (p * p)
        }
    };
    let weights = |t: f32| {
        // Taps at floor(t) - 2 ..= floor(t) + 3 about source position t.
        let base = t.floor();
        let w: [f32; 6] = std::array::from_fn(|k| lanczos(t - (base + k as f32 - 2.0)));
        let sum: f32 = w.iter().sum();
        (base as i64 - 2, w.map(|v| v / sum))
    };
    let (ow, oh) = (w * f, h * f);
    // Across, then down; the source texel centres at (i + 0.5).
    let mut rows = vec![[0f32; 4]; (ow * h) as usize];
    for y in 0..hi {
        for x in 0..ow {
            let (x0, k) = weights((x as f32 + 0.5) / f as f32 - 0.5);
            let mut sum = [0f32; 4];
            for (j, wk) in k.iter().enumerate() {
                let p = px(x0 + j as i64, y);
                (0..4).for_each(|c| sum[c] += wk * p[c]);
            }
            rows[(y as u32 * ow + x) as usize] = sum;
        }
    }
    // The picture's own detail: luminance less its 3x3 blur.
    let lum = |p: [f32; 4]| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
    let detail: Vec<f32> = (0..hi)
        .flat_map(|y| (0..wi).map(move |x| (x, y)))
        .map(|(x, y)| {
            let blur: f32 = (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy))).map(|(dx, dy)| lum(px(x + dx, y + dy))).sum::<f32>() / 9.0;
            lum(px(x, y)) - blur
        })
        .collect();
    let detail_at = |u: f32, v: f32| {
        // Bilinear, wrapping, in source texels.
        let (x, y) = (u - 0.5, v - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let d = |dx: i64, dy: i64| detail[at(x0 as i64 + dx, y0 as i64 + dy) / 4];
        (d(0, 0) * (1.0 - fx) + d(1, 0) * fx) * (1.0 - fy) + (d(0, 1) * (1.0 - fx) + d(1, 1) * fx) * fy
    };
    let mut out = vec![0u8; (ow * oh * 4) as usize];
    for y in 0..oh {
        let (y0, k) = weights((y as f32 + 0.5) / f as f32 - 0.5);
        for x in 0..ow {
            let mut sum = [0f32; 4];
            for (j, wk) in k.iter().enumerate() {
                let p = rows[((y0 + j as i64).rem_euclid(hi) as u32 * ow + x) as usize];
                (0..4).for_each(|c| sum[c] += wk * p[c]);
            }
            // Clamped to the four nearest source texels: no ringing.
            let (sx, sy) = ((x as f32 + 0.5) / f as f32 - 0.5, (y as f32 + 0.5) / f as f32 - 0.5);
            let (nx, ny) = (sx.floor() as i64, sy.floor() as i64);
            let near = [px(nx, ny), px(nx + 1, ny), px(nx, ny + 1), px(nx + 1, ny + 1)];
            for c in 0..4 {
                let lo = near.iter().map(|p| p[c]).fold(f32::MAX, f32::min);
                let hi = near.iter().map(|p| p[c]).fold(f32::MIN, f32::max);
                sum[c] = sum[c].clamp(lo, hi);
            }
            // The finer octave: the picture's detail at twice its frequency.
            let (u, v) = ((x as f32 + 0.5) / f as f32 * 2.0, (y as f32 + 0.5) / f as f32 * 2.0);
            let fine = DETAIL * detail_at(u, v);
            let a = sum[3];
            let o = ((y * ow + x) * 4) as usize;
            for c in 0..3 {
                let straight = if a > 1e-5 { (sum[c] / a + fine).clamp(0.0, 1.0) } else { 0.0 };
                out[o + c] = (straight * 255.0).round() as u8;
            }
            out[o + 3] = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    (out, ow, oh)
}

/// Level 0 and its box-filtered levels down to 1 texel each way.
pub(crate) fn chain(level0: Vec<u8>, w: u32, h: u32) -> Vec<Vec<u8>> {
    let mut levels = vec![level0];
    let (mut w, mut h) = (w, h);
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let last = levels.last().expect("a level");
        let mut out = vec![0u8; (nw * nh * 4) as usize];
        for y in 0..nh {
            for x in 0..nw {
                let mut sum = [0u32; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (sx, sy) = ((2 * x + dx).min(w - 1), (2 * y + dy).min(h - 1));
                    let i = ((sy * w + sx) * 4) as usize;
                    for c in 0..4 {
                        sum[c] += u32::from(last[i + c]);
                    }
                }
                let o = ((y * nw + x) * 4) as usize;
                for c in 0..4 {
                    out[o + c] = (sum[c] / 4) as u8;
                }
            }
        }
        levels.push(out);
        (w, h) = (nw, nh);
    }
    levels
}

fn leaf(shader: &str) -> String {
    shader.rsplit(['\\', '/']).next().unwrap_or(shader).to_ascii_lowercase()
}

/// A shader's tag name as the parts are keyed: lower case, backslashes.
/// The whole path is the identity (`moon`, `earth_matte` and
/// `ring_afternoon` are leaves of several skies' different art).
pub fn normal(shader: &str) -> String {
    shader.to_ascii_lowercase().replace('/', "\\")
}

/// Where a part was read from: the sky's render model, and the part's
/// section and index in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Origin {
    pub model: u32,
    pub section: u16,
    pub part: u8,
}

/// A part's state in the store: read (cheap), then built when a body wears
/// it under the 3D sky.
enum Built {
    Raw(Box<Prepared>),
    Done(Arc<Part>),
}

/// One part offered, by its full identity.
struct Slot {
    origin: Origin,
    /// [`normal`] of the shader's tag name.
    name: String,
    ring: bool,
    survey: SurveyPart,
    state: Built,
}

/// The parts and surveys of the map loaded, by sky model. A new map clears
/// it ([`begin_map`]); a sky model reloading clears its own part
/// ([`begin_model`]). The camera's sky is [`Store::active`]: only its parts
/// are surveyed, replaced and worn.
struct Store {
    /// The map load the slots belong to.
    map: u64,
    slots: Vec<Slot>,
    /// The sky models loaded, in load order.
    begun: Vec<u32>,
    /// The sky model the camera draws ([`select`]).
    selected: Option<u32>,
    /// Changes whenever the slots or the selection do.
    key: u64,
    /// The painted parts far items replace (a carrier, a skyline), by the
    /// sky model that drew them: survey only, no body wears them
    /// ([`offer_far_survey`]).
    far: Vec<(Origin, SurveyPart)>,
    /// The sky models that are donors ([`mark_donor`]): a `sky ` tag Studio
    /// copied into the map for the preset's art. The camera never draws
    /// one; its parts are the survey's and the bodies' art after the
    /// camera's own sky's.
    donors: Vec<u32>,
    /// The sky models whose load is in flight, each its own immutable result
    /// until it is whole: the loader offers into its stage, and
    /// [`commit_model_in`] puts the whole of it in force at once, or
    /// [`abort_model_in`] drops it. Nothing here is surveyed or worn.
    staging: Vec<Staged>,
    /// What the loader made of each sky part it looked at ([`note_part`]),
    /// for the agent's `render.environment {parts: true}`. Bounded by
    /// [`TRAIL_MAX`]; cleared with the map ([`begin_map`]).
    trail: Vec<TrailPart>,
    /// Parts looked at beyond [`TRAIL_MAX`], not kept.
    trail_dropped: u32,
}

/// The most parts the trail keeps.
pub const TRAIL_MAX: usize = 1024;

/// What became of one sky part the loader looked at
/// (`native_objects_glue::sky::offer_paints`).
#[derive(Clone, Debug, PartialEq)]
pub struct TrailPart {
    pub origin: Origin,
    /// The part's shader tag name; empty when it has none.
    pub shader: String,
    /// `ring`, `planet`, `moon`, `sun`, `far` (a part a far item replaces) or `none`.
    pub kind: &'static str,
    /// Whether the sky draws it (a layer-15 pass or a stored mesh).
    pub drawn: bool,
    /// `body`, `far_survey`, `mesh` or `skipped`.
    pub offered: &'static str,
    /// Why it was skipped; empty otherwise.
    pub why: String,
}

/// One sky model's load, offered to and not yet in force.
struct Staged {
    /// The map load that began it ([`begin_model_in`]).
    map: u64,
    model: u32,
    slots: Vec<Slot>,
    far: Vec<(Origin, SurveyPart)>,
}

impl Store {
    const fn new() -> Self {
        Self { map: 0, slots: Vec::new(), begun: Vec::new(), selected: None, key: 1, far: Vec::new(), donors: Vec::new(), staging: Vec::new(), trail: Vec::new(), trail_dropped: 0 }
    }

    /// The sky model whose parts count: the camera's, else the last loaded
    /// that is not a donor (a map whose only sky is a donor uses it).
    fn active(&self) -> Option<u32> {
        self.selected.or_else(|| self.begun.iter().rev().copied().find(|m| !self.donors.contains(m))).or_else(|| self.begun.last().copied())
    }

    /// What the survey reads of sky model `model`: its parts, its far
    /// parts, then the donor skies' parts.
    fn surveyed_of(&self, model: u32) -> Vec<SurveyPart> {
        let parts = self.slots.iter().filter(|slot| slot.origin.model == model).map(|slot| slot.survey.clone());
        let far = self.far.iter().filter(|(origin, _)| origin.model == model).map(|(_, survey)| survey.clone());
        // The donor skies' parts follow: a preset's body whose art only a donor
        // holds is placed by where the donor paints it.
        let donors = self.slots.iter().filter(|slot| slot.origin.model != model && self.donors.contains(&slot.origin.model)).map(|slot| slot.survey.clone());
        parts.chain(far).chain(donors).collect()
    }

    /// Every sky model of the level whose far items resolve: each loaded
    /// sky, donors included. A preset's seed sky is loaded as a donor, and on
    /// a level whose own sky it is (05a's temple sky) it is also the sky in
    /// force; a donor that is never in force has items that never draw (the
    /// draw takes the sky of the frame, `sky_far::items_for`).
    fn far_models(&self) -> Vec<u32> {
        if self.begun.is_empty() { vec![0] } else { self.begun.clone() }
    }

    /// The slot of the donor skies' parts named exactly `want` (normalised),
    /// of ring-ness `ring` when given: a body's art the camera's own sky
    /// lacks. By the whole path only; the latest offered wins.
    fn find_donor(&self, want: &str, ring: Option<bool>) -> Option<usize> {
        let active = self.active();
        self.slots
            .iter()
            .enumerate()
            .filter(|(_, s)| Some(s.origin.model) != active && self.donors.contains(&s.origin.model) && s.name == want && ring.is_none_or(|r| s.ring == r))
            .map(|(i, _)| i)
            .next_back()
    }

    /// The slot `source` names among the active sky's parts, of ring-ness
    /// `ring` when given: by the whole path, normalised; a source with no
    /// path (a saved body from before sources were whole) by its leaf when
    /// one part has it. The latest offered of equal names wins.
    fn find(&self, source: &str, ring: Option<bool>) -> Option<usize> {
        let model = self.active()?;
        let want = normal(source);
        let of_model = move || self.slots.iter().enumerate().filter(move |(_, s)| s.origin.model == model && ring.is_none_or(|r| s.ring == r));
        if let Some((i, _)) = of_model().rfind(|(_, s)| s.name == want) {
            return Some(i);
        }
        if !want.contains('\\') {
            let mut same = of_model().filter(|(_, s)| leaf(&s.name) == want);
            if let (Some((i, _)), None) = (same.next(), same.next()) {
                return Some(i);
            }
        }
        // The art the camera's own sky lacks: a donor sky's part of that name.
        if want.contains('\\') {
            return self.find_donor(&want, ring);
        }
        None
    }

    /// The part in slot `i`, built if it was not.
    fn built(&mut self, i: usize) -> Arc<Part> {
        let slot = &mut self.slots[i];
        if let Built::Done(part) = &slot.state {
            return Arc::clone(part);
        }
        let Built::Raw(raw) = std::mem::replace(&mut slot.state, Built::Done(Arc::new(placeholder()))) else { unreachable!("not built means raw") };
        let part = Arc::new((*raw).build());
        slot.state = Built::Done(Arc::clone(&part));
        part
    }
}

/// The part a slot holds for the instant it is being built.
fn placeholder() -> Part {
    Part {
        frame: Placed::of(&sky3d::Body::of(BodyKind::Planet)),
        triangles: Vec::new(),
        levels: Vec::new(),
        size: (1, 1),
        look: Look::default(),
        margin: SPHERE_MARGIN,
        survey: SurveyPart::default(),
        band: None,
        phase: None,
    }
}

static STORE: Mutex<Store> = Mutex::new(Store::new());

fn store() -> std::sync::MutexGuard<'static, Store> {
    STORE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Held by whoever changes what is in force (a map begun, a sky model
/// committed or selected, a preset set, an explicit body set): one
/// publication at a time, each reading the store and the preset it resolves
/// from under the lock, so a slow older resolution can never write over a
/// newer one. Taken before the store, the preset and the bodies' own locks,
/// never while holding one.
static PUBLISH: Mutex<()> = Mutex::new(());

fn publishing() -> std::sync::MutexGuard<'static, ()> {
    PUBLISH.lock().unwrap_or_else(|e| e.into_inner())
}

/// An explicit set of bodies (Studio's edit, `render.environment`'s list,
/// a map's saved bodies, [`sky_bodies::set_bodies`]) supersedes the preset
/// still waiting for the sky's parts, and any resolution under way: runs
/// `set` with the pending preset dropped, in one publication.
pub(crate) fn override_with(set: impl FnOnce()) {
    let _publish = publishing();
    *PRESET.lock().unwrap_or_else(|e| e.into_inner()) = None;
    set();
}

/// Starts a map load's skies: the parts and surveys of the last map are
/// dropped, with their pictures and mips, whatever the new map holds (a map
/// with no sky model starts a survey too: it has none), and the bodies in
/// force are read again against what is offered next.
pub fn begin_map(map: u64) {
    {
        let _publish = publishing();
        {
            let mut s = store();
            s.map = map;
            s.slots.clear();
            s.far.clear();
            s.begun.clear();
            s.donors.clear();
            s.staging.clear();
            s.trail.clear();
            s.trail_dropped = 0;
            s.selected = None;
            s.key = s.key.wrapping_add(1);
        }
        refresh_locked();
    }
    // The last map's pictures, strips and albedos leave every device too,
    // outside the publication: a frame holding its device's lock asks for it.
    // Without the `gpu` feature there is no device to leave.
    #[cfg(feature = "gpu")]
    crate::sky_draw::release_paint_everywhere();
}

/// The map load whose skies are offered ([`begin_map`]'s), 0 before any.
pub fn map_loaded() -> u64 {
    store().map
}

/// Drops everything offered (the 3D sky's parts and surveys): what a map
/// retiring or a device lost leaves nothing of.
pub fn release() {
    begin_map(0);
}

/// Starts the load of sky model `model`: the parts it offers next are its
/// survey ([`surveyed`]), what an earlier load of it offered is dropped, and
/// the other sky models' parts stay theirs.
pub fn begin_model(model: u32) {
    {
        let mut s = store();
        s.slots.retain(|slot| slot.origin.model != model);
        s.far.retain(|(origin, _)| origin.model != model);
        s.begun.retain(|m| *m != model);
        s.donors.retain(|m| *m != model);
        s.trail.retain(|t| t.origin.model != model);
        s.begun.push(model);
        s.key = s.key.wrapping_add(1);
    }
    refresh();
}

/// Records what the loader made of one sky part ([`TrailPart`]). `generation`
/// is the map load the part belongs to: a stale one is dropped (`false`).
/// A part looked at again (same origin) replaces its entry.
pub fn note_part(generation: Option<u64>, part: TrailPart) -> bool {
    let mut s = store();
    if generation.is_some_and(|g| g != s.map) {
        return false;
    }
    if let Some(old) = s.trail.iter_mut().find(|t| t.origin == part.origin) {
        *old = part;
    } else if s.trail.len() < TRAIL_MAX {
        s.trail.push(part);
    } else {
        s.trail_dropped += 1;
    }
    true
}

/// Starts sky model `model`'s load for map load `map`, as a stage of its own
/// ([`Staged`]): what the loader offers next ([`offer_prepared_in`],
/// [`offer_far_survey_in`]) is invisible to the survey, the replacement set
/// and the bodies until [`commit_model_in`] puts it all in force at once, so
/// a half-read sky never publishes a partial body list. `false` when `map` is
/// no longer the map load whose skies are offered ([`begin_map`]): the load
/// is stale and must stop offering.
pub fn begin_model_in(map: u64, model: u32) -> bool {
    let mut s = store();
    if s.map != map {
        return false;
    }
    s.staging.retain(|g| g.model != model);
    s.trail.retain(|t| t.origin.model != model);
    s.staging.push(Staged { map, model, slots: Vec::new(), far: Vec::new() });
    true
}

/// [`offer_prepared`] into the stage [`begin_model_in`] made for
/// `origin.model`. `false` when the map load is no longer `map` or no stage
/// is open: the part is dropped.
pub fn offer_prepared_in(map: u64, origin: Origin, shader: &str, part: Prepared) -> bool {
    let slot = Slot { origin, name: normal(shader), ring: part.frame.ring, survey: part.survey.clone(), state: Built::Raw(Box::new(part)) };
    let mut s = store();
    if s.map != map {
        return false;
    }
    let Some(stage) = s.staging.iter_mut().find(|g| g.map == map && g.model == origin.model) else { return false };
    stage.slots.retain(|o| !(o.origin == slot.origin && o.name == slot.name));
    stage.slots.push(slot);
    true
}

/// [`offer_far_survey`] into the stage of `origin.model`, the part's picture
/// named `bitmap`. `false` when the map load is no longer `map` or no stage
/// is open. A picture that reads as nothing is said and is not a stale load.
pub fn offer_far_survey_in(map: u64, origin: Origin, shader: &str, picture: &Picture<'_>, bitmap: Option<String>) -> bool {
    let part = match far_survey(shader, picture) {
        Ok(part) => SurveyPart { bitmap, ..part },
        Err(why) => {
            logging::warn!(target: "native_render", "3D sky: no survey for a far item's painted part: {why}");
            return store().map == map;
        }
    };
    let mut s = store();
    if s.map != map {
        return false;
    }
    let Some(stage) = s.staging.iter_mut().find(|g| g.map == map && g.model == origin.model) else { return false };
    stage.far.retain(|(o, p)| !(*o == origin && p.shader == part.shader));
    stage.far.push((origin, part));
    true
}

/// Puts sky model `model`'s whole load in force: its parts and far parts
/// replace the ones an earlier load of it offered, it is marked a donor when
/// `donor`, and the bodies are read again once, against the whole of it (an
/// empty sky publishes its emptiness, [`resolve_preset`]). `false`, and
/// nothing in force, when `map` is no longer the map load or the stage is
/// gone (a new map began meanwhile).
pub fn commit_model_in(map: u64, model: u32, donor: bool) -> bool {
    let _publish = publishing();
    {
        let mut s = store();
        if s.map != map {
            return false;
        }
        let Some(at) = s.staging.iter().position(|g| g.map == map && g.model == model) else { return false };
        let stage = s.staging.remove(at);
        s.slots.retain(|slot| slot.origin.model != model);
        s.far.retain(|(origin, _)| origin.model != model);
        s.begun.retain(|m| *m != model);
        s.donors.retain(|m| *m != model);
        s.begun.push(model);
        if donor {
            s.donors.push(model);
        }
        s.slots.extend(stage.slots);
        s.far.extend(stage.far);
        s.key = s.key.wrapping_add(1);
    }
    refresh_locked();
    true
}

/// Drops sky model `model`'s open stage (its load failed, or the map load it
/// belongs to is gone): what it offered never was.
pub fn abort_model_in(map: u64, model: u32) {
    let mut s = store();
    s.staging.retain(|g| !(g.map == map && g.model == model));
}

/// [`begin_model`] for a caller that has one sky (the agent's survey, tests).
pub fn begin_survey() {
    begin_model(0);
}

/// Makes `model` the sky the camera draws: its parts are the survey, the
/// replacement set and what the bodies wear, and the bodies in force are
/// read again against them (a BSP or cinematic switch to another sky, or a
/// sky with no parts). Whether it changed.
pub fn select(model: u32) -> bool {
    {
        let mut s = store();
        if s.selected == Some(model) {
            return false;
        }
        s.selected = Some(model);
        s.key = s.key.wrapping_add(1);
    }
    refresh();
    true
}

/// What the survey reads of the camera's sky: each part offered for its
/// model since its load began, for `sky3d::bodies_from_survey` (the agent's
/// `render.environment {bodies: "survey"}`).
pub fn surveyed() -> Vec<SurveyPart> {
    let s = store();
    let Some(model) = s.active() else { return Vec::new() };
    s.surveyed_of(model)
}

/// Marks sky model `model` (loaded, its parts offered) a donor: a `sky `
/// tag of the map that is there for a preset's art (Studio copied it from
/// the user's installed maps, `patch_store::sky_acquire`), named by the
/// preset's `seed` ([`donor_seed`]). The camera does not draw it; its parts
/// are among the survey and the art a body wears when the camera's own sky
/// holds none of that name.
pub fn mark_donor(model: u32) {
    {
        let mut s = store();
        if !s.donors.contains(&model) {
            s.donors.push(model);
        }
        s.key = s.key.wrapping_add(1);
    }
    refresh();
}

/// The `sky ` tag path the preset in force reads its art from
/// (`SkyPreset::seed`): the load marks the sky model of that tag a donor
/// ([`mark_donor`]).
pub fn donor_seed() -> Option<String> {
    PRESET.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|p| p.preset.seed.clone())
}

/// Whether a donor sky holds the part `shader` (by its whole name): a
/// body wearing it has no part in the camera's sky to hide, which is no gap.
pub fn in_donor(shader: &str) -> bool {
    let s = store();
    let want = normal(shader);
    s.slots.iter().any(|slot| s.donors.contains(&slot.origin.model) && slot.name == want)
}

/// The part of `source` (a body's source, a shader's tag name) among the
/// camera's sky's, of `kind`, as its whole normalised name: what a body
/// replaces and what the sky draw leaves out (`sky_bodies::set_bodies`).
/// `None`: the sky holds no such part, so the body is not drawn and the
/// original part is.
pub fn replacement(source: &str, kind: BodyKind) -> Option<String> {
    let s = store();
    s.find(source, Some(kind == BodyKind::Ring)).map(|i| s.slots[i].name.clone())
}

/// Offers the read part whose shader is `shader` (the sky's load reads it,
/// [`prepare`]) from `origin`; a body whose `source` names it wears it, built
/// once it does.
pub fn offer_prepared(origin: Origin, shader: &str, part: Prepared) {
    push(Slot { origin, name: normal(shader), ring: part.frame.ring, survey: part.survey.clone(), state: Built::Raw(Box::new(part)) });
}

/// Offers the built part whose shader is `shader` (a caller that built it,
/// [`part`]) as the active sky's: [`offer_prepared`] without the deferral.
pub fn offer(shader: &str, part: Part) {
    let model = {
        let mut s = store();
        let model = s.active().unwrap_or(0);
        if !s.begun.contains(&model) {
            s.begun.push(model);
        }
        model
    };
    let origin = Origin { model, section: 0, part: u8::MAX };
    push(Slot { origin, name: normal(shader), ring: part.frame.ring, survey: part.survey.clone(), state: Built::Done(Arc::new(part)) });
}

fn push(slot: Slot) {
    {
        let mut s = store();
        // The same part offered again (a reload) takes the place of its last.
        s.slots.retain(|o| !(o.origin == slot.origin && o.name == slot.name));
        s.slots.push(slot);
        s.key = s.key.wrapping_add(1);
    }
    refresh();
}

/// Reads the bodies in force again against what is offered: a preset's from
/// the survey, a saved set's by which of their parts the camera's sky holds.
fn refresh() {
    let _publish = publishing();
    refresh_locked();
}

/// [`refresh`] by a caller that holds [`publishing`].
fn refresh_locked() {
    resolve_preset();
    sky_bodies::reapply();
}

/// Whether the preset in force has a far item that replaces the painted
/// part whose shader is `shader` (`sky_light::far`): the sky's load then
/// offers that part to the survey ([`offer_far_survey`]) so the item can
/// stand where it was painted.
pub fn names_far_part(shader: &str) -> bool {
    PRESET
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|p| p.preset.far.iter().any(|f| f.replaces.iter().any(|r| sky_light::far::same_part(r, shader))))
}

/// The survey of a painted part that is no body (a carrier, a skyline): its
/// triangles' directions, and where its picture draws.
pub fn far_survey(shader: &str, picture: &Picture<'_>) -> Result<SurveyPart, String> {
    let (w, h) = (picture.width, picture.height);
    if w == 0 || h == 0 || picture.rgba.len() < (w * h * 4) as usize || picture.corners.len() < 3 {
        return Err(format!("{shader}: no picture or no triangles"));
    }
    let rgba = &picture.rgba[..(w * h * 4) as usize];
    let directions: Vec<([f32; 3], [f32; 2])> = picture.corners.iter().map(|&(p, uv)| (unit(p), uv)).collect();
    let mut drawn = sky3d::drawn_directions(&directions, rgba, w, h);
    if drawn.is_empty()
        && let Some(lit) = sky3d::alpha_from_light(rgba)
    {
        drawn = sky3d::drawn_directions(&directions, &lit, w, h);
    }
    let (colour, coverage) = sky3d::picture_stats(rgba);
    Ok(SurveyPart { shader: shader.to_owned(), directions: directions.iter().map(|c| c.0).collect(), colour, coverage, drawn, bitmap: None })
}

/// Offers the painted part `shader` to the survey for the far items that
/// replace it ([`names_far_part`]); the preset's far list resolves again.
/// It is no body: it joins the survey only (`sky3d::bodies_from_survey`
/// reads the parts named for a ring, a planet or a moon).
pub fn offer_far_survey(origin: Origin, shader: &str, picture: &Picture<'_>, bitmap: Option<String>) {
    match far_survey(shader, picture) {
        Ok(part) => {
            let part = SurveyPart { bitmap, ..part };
            {
                let mut s = store();
                s.far.retain(|(o, p)| !(*o == origin && p.shader == part.shader));
                s.far.push((origin, part));
                s.key = s.key.wrapping_add(1);
            }
            refresh();
        }
        Err(why) => logging::warn!(target: "native_render", "3D sky: no survey for a far item's painted part: {why}"),
    }
}

/// The sky preset a map load drew its 3D sky from, still waiting for the
/// sky's parts ([`set_preset`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub preset: SkyPreset,
    /// The map is one the preset names: its sky is the preset's own
    /// (`SkyPreset::resolve_all`).
    pub own: bool,
    /// The owner's edits of single bodies, applied after the preset resolves
    /// (`sky_light::selection::apply_edits`).
    pub edits: Vec<sky_light::selection::BodyEdit>,
    /// The map load the preset was made for (`native_map_work::generation`,
    /// [`begin_map`]'s): it resolves only from that load's skies, so a map's
    /// preset never reads the last map's survey while its own is still to
    /// begin. `None`: whatever map is loaded (an agent's or Studio's set).
    pub generation: Option<u64>,
}

static PRESET: Mutex<Option<Pending>> = Mutex::new(None);

/// Puts a map load's preset in force (`None`: none): its bodies are the
/// sky's survey read as the preset places them (`SkyPreset::resolve`), put
/// in force now from the parts offered so far when it places any by
/// survey, and again as each further part is offered ([`offer`]); a
/// preset of fixed bodies is put in force now. The saved bodies of a map
/// are not a preset's: a load that has them sets none.
pub fn set_preset(pending: Option<Pending>) {
    let _publish = publishing();
    // A map load's far items go with the map's: the new preset's are
    // resolved below, and a load with none leaves none.
    crate::sky_far::clear();
    *PRESET.lock().unwrap_or_else(|e| e.into_inner()) = pending;
    resolve_preset();
}

/// The bodies and far items the preset in force gives for the parts
/// offered so far (`sky_far`: the far items the render glue loads).
///
/// Called under [`publishing`] only: the preset and the survey it resolves
/// from are read inside the one publication, and a preset made for another
/// map load than the one whose skies are offered ([`Pending::generation`])
/// resolves nothing yet (the last map's survey is not its own). A sky that
/// offers no part publishes its emptiness: the bodies the last sky read are
/// not the new one's.
fn resolve_preset() {
    let Some(p) = PRESET.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    if p.generation.is_some_and(|g| g != store().map) {
        return;
    }
    let parts = surveyed();
    // A far item placed by survey waits for the sky's parts; fixed ones
    // need none. Each sky of the level resolves its own items from its own
    // parts, not only the sky in force: a level that opens in a cinematic
    // sky and plays under another still has the second's items, and the
    // draw takes the sky of the frame (`sky_far::items_for`).
    let (epoch, per_model) = {
        let s = store();
        let per: Vec<(u32, Vec<SurveyPart>)> = s.far_models().into_iter().map(|m| (m, s.surveyed_of(m))).collect();
        (s.map, per)
    };
    for (model, mparts) in &per_model {
        let far_ready = if p.preset.far_needs_survey() { !mparts.is_empty() } else { !p.preset.far.is_empty() };
        if !far_ready {
            continue;
        }
        let (far, said) = p.preset.resolve_far(mparts);
        // A load's refusals wait for every sky ([`far_refusals`]): one sky
        // that paints none of an item's parts is no refusal of the item.
        let said: Vec<String> = said.into_iter().filter(|l| p.generation.is_none() || !l.contains(PAINTS_NONE)).collect();
        if !said.is_empty() {
            logging::info!(target: "native_render", "3D sky preset {:?}: sky model {model}: {}", p.preset.label, said.join(", "));
        }
        crate::sky_far::set_wanted(epoch, *model, far);
    }
    if p.preset.needs_survey() && parts.is_empty() {
        sky_bodies::set_bodies_resolved(&[]);
        return;
    }
    let r = p.preset.resolve_with_edits(&parts, p.own, &p.edits);
    // The parts the preset requires and the sky does not hold (yet: the sky's
    // parts arrive one by one) are said apart from what was placed.
    if !r.failures.is_empty() {
        logging::info!(target: "native_render", "3D sky preset {:?}: not yet whole: {}", p.preset.label, r.failures.join("; "));
    }
    logging::info!(target: "native_render", "3D sky preset {:?}: {}", p.preset.label, r.notes.join(", "));
    sky_bodies::set_bodies_resolved(&r.bodies);
}

/// The sky models the map load began, each with what the loader made of its
/// parts ([`note_part`]) and the far items wanted for it
/// (`render.environment {parts: true}`), and the level's far refusals
/// ([`far_refusals`]): `{sky_parts: [...], far: {models, refusals}}`.
pub fn parts_report() -> serde_json::Value {
    use serde_json::json;
    let preset = PRESET.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let (map, active, models, trail, dropped) = {
        let s = store();
        let mut all: Vec<u32> = s.begun.clone();
        for m in s.staging.iter().map(|g| g.model).chain(s.trail.iter().map(|t| t.origin.model)) {
            if !all.contains(&m) {
                all.push(m);
            }
        }
        let rows: Vec<(u32, bool, bool, bool)> =
            all.iter().map(|m| (*m, s.donors.contains(m), s.begun.contains(m), Some(*m) == s.active())).collect();
        (s.map, s.active(), rows, s.trail.clone(), s.trail_dropped)
    };
    let sky_parts: Vec<_> = models
        .iter()
        .map(|(model, donor, committed, is_active)| {
            let parts: Vec<_> = trail
                .iter()
                .filter(|t| t.origin.model == *model)
                .map(|t| {
                    json!({
                        "section": t.origin.section, "part": t.origin.part, "shader": t.shader, "kind": t.kind,
                        "drawn": t.drawn, "offered": t.offered, "why": t.why,
                    })
                })
                .collect();
            json!({ "model": model, "donor": donor, "active": is_active, "committed": committed, "parts": parts })
        })
        .collect();
    let far: Vec<_> = models
        .iter()
        .map(|(model, ..)| {
            let placed = crate::sky_far::items_of(map, *model);
            let items: Vec<_> = preset
                .iter()
                .flat_map(|p| p.preset.far.iter().enumerate())
                .map(|(index, f)| {
                    let name = match f.kind() {
                        Ok(sky_light::far::FarKind::Model { path, .. }) => path,
                        Ok(sky_light::far::FarKind::Structure { bsp, .. }) => bsp,
                        Err(why) => format!("({why})"),
                    };
                    json!({ "name": name, "replaces": f.replaces, "placed": placed.iter().any(|i| i.index == index) })
                })
                .collect();
            json!({ "model": model, "items": items })
        })
        .collect();
    json!({
        "sky_parts": sky_parts, "active": active, "trail_dropped": dropped,
        "far": { "models": far, "refusals": far_refusals() },
    })
}

/// The words `sky_light::far::resolve` says of an item no part of the
/// loaded sky is painted for.
const PAINTS_NONE: &str = "paints none of the parts it replaces";

/// The far items of the preset in force that no sky of the level paints,
/// one line each naming the level's skies: what the map's objects load
/// says once every sky is in force. A level whose skies have not all been
/// offered says nothing yet.
pub fn far_refusals() -> Vec<String> {
    let Some(p) = PRESET.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return Vec::new() };
    let per_model: Vec<(u32, Vec<String>)> = {
        let s = store();
        if p.generation.is_some_and(|g| g != s.map) {
            return Vec::new();
        }
        s.far_models()
            .into_iter()
            .map(|m| (m, p.preset.resolve_far(&s.surveyed_of(m)).1.into_iter().filter(|l| l.contains(PAINTS_NONE)).collect()))
            .collect()
    };
    unpainted(&per_model)
}

/// The refusal lines every sky of `per_model` (its id, and what it said of
/// the items it paints none of) shares, each naming the skies.
fn unpainted(per_model: &[(u32, Vec<String>)]) -> Vec<String> {
    let Some((_, first)) = per_model.first() else { return Vec::new() };
    let skies = per_model.iter().map(|(m, _)| m.to_string()).collect::<Vec<_>>().join(", ");
    first
        .iter()
        .filter(|line| per_model.iter().all(|(_, said)| said.contains(line)))
        .map(|line| format!("{line} (the level's skies, sky models {skies}, paint none of them)"))
        .collect()
}

/// The part the camera's sky offered for `shader`, by its whole name (a
/// name with no path by its leaf, when one part has it), built.
pub fn part_of(shader: &str) -> Option<Arc<Part>> {
    let mut s = store();
    let i = s.find(shader, None)?;
    Some(s.built(i))
}

/// What one body's rows carry of its part (`sky_bodies::rows`): the part's
/// own body, its combiner terms and where its triangles start, and how
/// many, among the bodies' triangles on the GPU (`sky_draw`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wear {
    pub part: Placed,
    pub look: Look,
    /// The part's first triangle among the uploaded ones.
    pub first: u32,
    /// How many triangles the part has.
    pub count: u32,
    /// [`Part::margin`].
    pub margin: f32,
    /// A ring's band ([`sky_ring::RingBand::rows`]).
    pub band: Option<sky_ring::BandRows>,
    /// A moon painted with a phase, whose albedo is bound (`sky_draw`,
    /// binding 28).
    pub phase: bool,
}

/// The parts the bodies in force wear, keyed by what they were chosen from.
#[derive(Clone, Debug, Default)]
pub struct Worn {
    /// Changes whenever a part is offered or the bodies' sources change.
    pub key: u64,
    /// By body (`sky_bodies::sources` order): `None` drawn not at all.
    pub parts: [Option<Arc<Part>>; MAX_BODIES],
    /// The bodies whose source part has none, by source: each is a named
    /// gap, drawn not at all.
    pub missing: Vec<String>,
}

/// What the bodies in force wear ([`worn_of`] of `sky_bodies::sources`).
pub fn worn() -> Worn {
    worn_of(&sky_bodies::sources())
}

/// The parts bodies of `sources` (kind and source part, body order) wear:
/// each its source's, of its own kind.
pub fn worn_of(sources: &[(BodyKind, Option<String>)]) -> Worn {
    let mut s = store();
    let mut key = s.key;
    let mut out = Worn::default();
    for (i, (kind, source)) in sources.iter().enumerate().take(MAX_BODIES) {
        let Some(source) = source else { continue };
        for b in source.bytes() {
            key = key.wrapping_mul(0x100_0000_01b3).wrapping_add(u64::from(b));
        }
        key = key.wrapping_mul(31).wrapping_add(i as u64);
        match s.find(source, Some(*kind == BodyKind::Ring)) {
            Some(at) => out.parts[i] = Some(s.built(at)),
            None => out.missing.push(source.clone()),
        }
    }
    out.key = key;
    out
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: [f32; 3], k: f32) -> [f32; 3] {
    a.map(|c| c * k)
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn len(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let l = len(v);
    if l > 1e-9 { scale(v, 1.0 / l) } else { [0.0, 0.0, 1.0] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sky_light::sky3d::Body;

    fn dir(yaw: f32, pitch: f32) -> [f32; 3] {
        let (y, p) = (yaw.to_radians(), pitch.to_radians());
        [p.cos() * y.cos(), p.cos() * y.sin(), p.sin()]
    }

    fn near(a: [f32; 3], b: [f32; 3], eps: f32) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < eps)
    }

    /// A card ahead of `c` at three times the dome's radius, `half` the
    /// tangent of its half-extent, picture `u` along the gnomonic frame's
    /// right, as two triangles.
    fn card(c: [f32; 3], half: f32) -> Vec<([f32; 3], [f32; 2])> {
        let [u, v] = sky_bodies::sphere_frame(c);
        let at = |s: f32, t: f32| scale(add(c, add(scale(u, s * half), scale(v, t * half))), 3.0);
        let quad = [(at(-1.0, -1.0), [0.0, 0.0]), (at(1.0, -1.0), [1.0, 0.0]), (at(1.0, 1.0), [1.0, 1.0]), (at(-1.0, 1.0), [0.0, 1.0])];
        vec![quad[0], quad[1], quad[2], quad[0], quad[2], quad[3]]
    }

    /// A disc of radius `r` (card fractions), solid, on a clear card.
    fn disc(w: u32, h: u32, r: f32) -> Vec<u8> {
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let (s, t) = ((x as f32 + 0.5) / w as f32 - 0.5, (y as f32 + 0.5) / h as f32 - 0.5);
                if s * s + t * t <= r * r {
                    rgba[((y * w + x) * 4) as usize..][..4].copy_from_slice(&[200, 200, 200, 255]);
                }
            }
        }
        rgba
    }

    /// A part whose bitmap holds its drawing in colour and leaves alpha
    /// clear (an additive sky part, Sanctuary's `ring_afternoon`) is read by
    /// its light and its picture's alpha is its brightness; a picture with
    /// no light still draws nothing.
    #[test]
    fn an_additive_part_with_clear_alpha_draws_by_its_light() {
        let c = dir(200.0, 15.0);
        let corners = card(c, 10f32.to_radians().tan());
        let mut rgba = disc(64, 64, 0.4);
        for t in rgba.chunks_exact_mut(4) {
            t[3] = 0;
        }
        let picture = Picture { corners: &corners, rgba: &rgba, width: 64, height: 64 };
        let planet = part(r"scenarios\skies\test\shaders\test_planet", &picture, Look::default()).expect("read by its light");
        let peak_alpha = planet.levels[0].chunks_exact(4).map(|t| t[3]).max();
        assert_eq!(peak_alpha, Some(200), "the peak alpha matches the disc's brightest channel");
        let blank = vec![0u8; 64 * 64 * 4];
        let picture = Picture { corners: &corners, rgba: &blank, width: 64, height: 64 };
        assert!(part(r"scenarios\skies\test\shaders\test_planet", &picture, Look::default()).is_err_and(|e| e.contains("draws nothing")));
    }

    /// A painted planet (a card at three times the dome's radius holding a
    /// disc, cut out by alpha) draws its card's own triangles: wherever a
    /// ray meets the card, the part's hit carries the card's base map
    /// coordinate along that ray, and off the card nothing is drawn.
    #[test]
    fn a_planet_draws_its_parts_triangles_with_their_own_coordinates() {
        let c = dir(200.0, 15.0);
        let [u, v] = sky_bodies::sphere_frame(c);
        let half = 10f32.to_radians().tan();
        let corners = card(c, half);
        let rgba = disc(64, 64, 0.4);
        let picture = Picture { corners: &corners, rgba: &rgba, width: 64, height: 64 };
        let part = part(r"scenarios\skies\test\shaders\test_planet", &picture, Look::default()).expect("a planet's part");
        assert!(!part.frame.ring && part.size == (256, 256) && part.levels.len() == 9 && part.triangles.len() == 2);
        // The card's corners are 1.25 times the disc's radius off its
        // middle along each side, so the reach is past 1.25 radii.
        assert!((part.margin - 1.25 * 2f32.sqrt() * 1.02).abs() < 0.06, "the card's corner: {}", part.margin);
        let (mut seen, mut off) = (0, 0);
        for i in -50i32..=50 {
            for j in -50i32..=50 {
                let d = unit(add(c, add(scale(u, i as f32 / 40.0 * half), scale(v, j as f32 / 40.0 * half))));
                // As authored the body is its own part's: the ray is its own.
                assert!(near(authored_ray(&part.frame, &part.frame, d).unwrap(), d, 1e-4), "the authored pose is the identity");
                let hits = part.hits(&part.frame, d);
                if i.abs() < 40 && j.abs() < 40 {
                    // One triangle, or both where it is on their shared edge.
                    assert!(!hits.is_empty() && hits.len() <= 2, "a ray on the card meets a triangle: {i} {j}: {hits:?}");
                    let want = [0.5 + 0.5 * i as f32 / 40.0, 0.5 + 0.5 * j as f32 / 40.0];
                    for hit in &hits {
                        assert!((hit.st[0] - want[0]).abs() < 1e-3 && (hit.st[1] - want[1]).abs() < 1e-3, "{:?} vs {want:?}", hit.st);
                    }
                    seen += 1;
                } else if i.abs() > 40 || j.abs() > 40 {
                    assert!(hits.is_empty(), "off the card nothing is drawn: {i} {j}");
                    off += 1;
                }
            }
        }
        assert!(seen > 2000 && off > 1000, "{seen} on the card, {off} off it");
        // Its picture, through the part's own tint: the disc's grey.
        let on = part.hits(&part.frame, c)[0];
        let grey = part.texel(on.st);
        assert!((0..4).all(|k| (grey[k] - [200.0 / 255.0, 200.0 / 255.0, 200.0 / 255.0, 1.0][k]).abs() < 2e-3), "{grey:?}");
    }

    /// The triangles are drawn in the order the sky drew them: a ray
    /// through two stacked cards meets both, first card first.
    #[test]
    fn overlapping_triangles_are_met_in_draw_order() {
        let c = dir(200.0, 15.0);
        let [u, v] = sky_bodies::sphere_frame(c);
        let half = 10f32.to_radians().tan();
        let mut corners = card(c, half);
        corners.extend(card(c, half));
        let rgba = disc(64, 64, 0.4);
        let picture = Picture { corners: &corners, rgba: &rgba, width: 64, height: 64 };
        let part = part(r"scenarios\skies\test\shaders\test_planet", &picture, Look::default()).expect("a planet's part");
        let d = unit(add(c, add(scale(u, 0.3 * half), scale(v, -0.2 * half))));
        let order: Vec<usize> = part.hits(&part.frame, d).iter().map(|h| h.triangle).collect();
        assert_eq!(order.len(), 2, "{order:?}");
        assert!(order[1] == order[0] + 2 && order[0] < 2, "the first card's triangle, then the second's: {order:?}");
    }

    /// A planet moved, and made twice as large, carries its card: the ray
    /// to its new middle reads the card's middle, and one 0.1 off the
    /// middle on its plane reads the card where it is half as far off its
    /// middle, the picture's rows and columns kept.
    #[test]
    fn a_moved_planet_carries_its_card() {
        let c = dir(200.0, 15.0);
        let half = 10f32.to_radians().tan();
        let corners = card(c, half);
        let rgba = disc(64, 64, 0.4);
        let picture = Picture { corners: &corners, rgba: &rgba, width: 64, height: 64 };
        let part = part(r"scenarios\skies\test\shaders\test_planet", &picture, Look::default()).expect("a planet's part");
        let mut b = part.frame;
        let moved = dir(120.0, 40.0);
        b.centre = scale(moved, len(b.centre) * 0.5);
        b.frame = sky_bodies::sphere_frame(moved);
        let k = view_scale(&b, &part.frame);
        assert!(k > 1.9 && k < 2.4, "nearer, so larger: {k}");
        let middle = part.hits(&b, moved);
        let hit = *middle.first().expect("its middle meets the card");
        assert!((hit.st[0] - 0.5).abs() < 0.05 && (hit.st[1] - 0.5).abs() < 0.05, "{:?}", hit.st);
        let middle = hit.st;
        let [u, v] = b.view_frame();
        for (s, t) in [(0.1f32, 0.0f32), (0.0, -0.1), (-0.07, 0.07)] {
            let d = unit(add(moved, add(scale(u, s), scale(v, t))));
            let hits = part.hits(&b, d);
            let hit = *hits.first().unwrap_or_else(|| panic!("on the card at {s} {t}"));
            let want = [middle[0] + 0.5 * s / k / half, middle[1] + 0.5 * t / k / half];
            assert!((hit.st[0] - want[0]).abs() < 0.01 && (hit.st[1] - want[1]).abs() < 0.01, "{:?} vs {want:?}", hit.st);
        }
        // Behind the body's plane nothing is drawn.
        assert!(part.hits(&b, scale(moved, -1.0)).is_empty());
    }

    /// The ring's axes: towards its centre from the eye, and round.
    fn axes(b: &Placed) -> ([f32; 3], [f32; 3]) {
        let e1 = unit(b.centre);
        (e1, cross(b.axis, e1))
    }

    /// The direction from the eye to the point `theta` round ring `b` from
    /// its far arch and `across` half-widths off its middle.
    fn ring_point(b: &Placed, theta: f32, across: f32) -> [f32; 3] {
        let (e1, e2) = axes(b);
        unit(add(add(b.centre, scale(add(scale(e1, theta.cos()), scale(e2, theta.sin())), b.radius)), scale(b.axis, across * b.half_width)))
    }

    /// A ring part painted over a third of the round only (a band opaque
    /// in its middle, fading at its ends), as quads of its retail
    /// triangles: it draws exactly those triangles with their coordinates,
    /// ends where they end (nothing past), is carried by a ring turned in
    /// Studio, and its whole strip is within its reach.
    #[test]
    fn a_ring_draws_its_painted_triangles_and_ends_where_they_end() {
        let b = Placed::of(&Body { yaw: 30.0, tilt: 5.0, ..Body::of(BodyKind::Ring) });
        let (e1, e2) = axes(&b);
        // A strip of quads round 120 degrees of the ring, either side of
        // the far arch, half-width across; picture u round, v across.
        let corner = |theta: f32, across: f32| add(add(b.centre, scale(add(scale(e1, theta.cos()), scale(e2, theta.sin())), b.radius)), scale(b.axis, across * b.half_width));
        let mut corners = Vec::new();
        let n = 24;
        for k in 0..n {
            let (t0, t1) = ((-60.0 + 120.0 * k as f32 / n as f32).to_radians(), (-60.0 + 120.0 * (k + 1) as f32 / n as f32).to_radians());
            let (s0, s1) = (k as f32 / n as f32, (k + 1) as f32 / n as f32);
            let q = [(corner(t0, -1.0), [s0, 0.0]), (corner(t1, -1.0), [s1, 0.0]), (corner(t1, 1.0), [s1, 1.0]), (corner(t0, 1.0), [s0, 1.0])];
            corners.extend([q[0], q[1], q[2], q[0], q[2], q[3]]);
        }
        let (w, h) = (64u32, 16u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let u = (x as f32 + 0.5) / w as f32;
                let a = (u.min(1.0 - u) * 8.0).min(1.0);
                rgba[((y * w + x) * 4) as usize..][..4].copy_from_slice(&[120, 140, 160, (a * 255.0) as u8]);
            }
        }
        let picture = Picture { corners: &corners, rgba: &rgba, width: w, height: h };
        let part = part(r"scenarios\skies\test\shaders\test_ring", &picture, Look::default()).expect("a ring's part");
        assert!(part.frame.ring && part.triangles.len() == 2 * n);
        assert!((RING_MARGIN..=RING_MARGIN_MAX).contains(&part.margin), "{}", part.margin);
        // Where each triangle is passed through, as authored and on the
        // ring turned 40 degrees about the zenith (the part's strip turned
        // with it): that triangle, its own coordinates.
        let mut turned = part.frame;
        turned.centre = sky_bodies::rotate(turned.centre, [0.0, 0.0, 1.0], 40f32.to_radians());
        turned.axis = sky_bodies::rotate(turned.axis, [0.0, 0.0, 1.0], 40f32.to_radians());
        for (index, (p, st)) in part.triangles.iter().enumerate() {
            for (a, c) in [(0.3f32, 0.3f32), (0.1, 0.7), (0.6, 0.1)] {
                let at = |k: usize| p[0][k] * (1.0 - a - c) + p[1][k] * a + p[2][k] * c;
                let want = [0, 1].map(|k| st[0][k] * (1.0 - a - c) + st[1][k] * a + st[2][k] * c);
                let d = unit([at(0), at(1), at(2)]);
                for (body, d) in [(&part.frame, d), (&turned, sky_bodies::rotate(d, [0.0, 0.0, 1.0], 40f32.to_radians()))] {
                    let hits = part.hits(body, d);
                    assert!(
                        hits.iter().any(|h| h.triangle == index && (h.st[0] - want[0]).abs() < 1e-3 && (h.st[1] - want[1]).abs() < 1e-3),
                        "triangle {index}: {hits:?} vs {want:?}"
                    );
                }
            }
        }
        // Past the painted ends, all the way to just short of the eye (the
        // seam under it at 180 degrees): nothing, as authored and turned.
        let drawn = part.frame;
        for i in 0..=100 {
            let theta = 75.0 + 95.0 * i as f32 / 100.0;
            for sign in [1.0f32, -1.0] {
                for across in [-0.9f32, 0.0, 0.9] {
                    let d = ring_point(&drawn, sign * theta.to_radians(), across);
                    assert!(part.hits(&drawn, d).is_empty(), "past the painted end at {} {across}", sign * theta);
                    let d = sky_bodies::rotate(d, [0.0, 0.0, 1.0], 40f32.to_radians());
                    assert!(part.hits(&turned, d).is_empty(), "turned, past the painted end at {} {across}", sign * theta);
                }
            }
        }
        // Off the band's sides, and straight up its axis: nothing.
        assert!(part.hits(&drawn, ring_point(&drawn, 0.0, part.margin + 0.5)).is_empty());
        assert!(part.hits(&drawn, drawn.axis).is_empty());
    }

    /// The shader's copies of the rows' stride and the bindings are these,
    /// and the shader holds none of the fill the triangles replaced.
    #[test]
    fn the_shader_reads_the_rows_as_laid_out_and_holds_no_fill() {
        let wgsl = include_str!("sky_draw.wgsl");
        for line in [
            format!("return block.bodies[{}u + {}u * i + k];", sky_bodies::HEADER_ROWS, sky_bodies::BODY_ROWS),
            format!("bodies: array<vec4f, {}>,", sky_bodies::ROWS),
        ] {
            assert!(wgsl.contains(&line), "sky_draw.wgsl lacks {line}");
        }
        for gone in [
            "paint_place", "paint_seen", "paint_bary", "paint_triangle", "paint_read", "paint_around", "paint_fill", "paint_over", "plain_layer", "paint_maps",
            "PAINT_RING_MARGIN", "PAINT_SPHERE_MAP", "PAINT_RING_MAP", "binding(21)",
        ] {
            assert!(!wgsl.contains(gone), "sky_draw.wgsl still holds {gone}");
        }
    }

    /// The upscale is four times each way up to its cap, keeps a flat
    /// picture flat, and keeps a hard edge inside the values either side
    /// of it (no ringing) and hard (the step lands within a source texel).
    #[test]
    fn the_upscale_keeps_flat_flat_and_edges_hard() {
        let flat = [90u8, 120, 200, 255].repeat(16 * 8);
        let (out, w, h) = upscale(&flat, 16, 8);
        assert_eq!((w, h), (64, 32));
        assert!(out.chunks_exact(4).all(|p| p.iter().zip([90u8, 120, 200, 255]).all(|(a, b)| a.abs_diff(b) <= 1)), "a flat picture stays flat");
        assert_eq!(upscale(&[0u8; 4 * 1024 * 2], 1024, 2).1, 2048, "capped on the long side");
        assert_eq!(upscale(&[0u8; 4 * 4096], 4096, 1).1, 4096, "never smaller");
        // Left half dark, right half light, alpha one: across a row the
        // values stay between, and the step takes at most one source texel.
        let mut edge = vec![0u8; 16 * 16 * 4];
        for (i, p) in edge.chunks_exact_mut(4).enumerate() {
            let v = if (i % 16) < 8 { 40 } else { 220 };
            p.copy_from_slice(&[v, v, v, 255]);
        }
        let (out, w, _) = upscale(&edge, 16, 16);
        let row: Vec<u8> = (0..w as usize).map(|x| out[(8 * w as usize + x) * 4]).collect();
        assert!(row.iter().all(|&v| (30..=230).contains(&v)), "no ringing: {row:?}");
        let between = row[16..48].iter().filter(|&&v| v > 60 && v < 200).count();
        assert!(between <= 4, "the step stays hard: {row:?}");
    }

    /// A part named for no body is none; a body wears only the part of its
    /// own source, of its own kind.
    #[test]
    fn a_body_wears_only_its_own_parts() {
        let corners = [([1.0, 0.0, 0.0], [0.0, 0.0]), ([1.0, 0.1, 0.0], [1.0, 0.0]), ([1.0, 0.0, 0.1], [0.0, 1.0])];
        let rgba = [255u8; 16];
        let picture = Picture { corners: &corners, rgba: &rgba, width: 2, height: 2 };
        assert!(part(r"skies\shaders\fog_band", &picture, Look::default()).is_err(), "not a body's part");
        let planet = Part {
            frame: Placed::of(&Body::of(BodyKind::Planet)),
            triangles: Vec::new(),
            levels: vec![vec![1, 2, 3, 255]],
            size: (1, 1),
            look: Look::default(),
            margin: SPHERE_MARGIN,
            survey: SurveyPart { shader: r"skies\x\shaders\Wear_Test_Planet".into(), ..SurveyPart::default() },
            band: None,
            phase: None,
        };
        let _one = alone();
        begin_survey();
        offer(r"skies\x\shaders\Wear_Test_Planet", planet.clone());
        assert_eq!(surveyed(), std::slice::from_ref(&planet.survey), "the sky being loaded's survey holds each part offered");
        assert_eq!(part_of("SKIES/x/shaders/wear_test_planet").as_deref(), Some(&planet), "by the whole name, case and slash aside");
        assert!(part_of("skies/other/wear_test_planet").is_none(), "another directory's part of the same leaf is another part");
        assert_eq!(part_of("wear_test_planet").as_deref(), Some(&planet), "a name with no path, by its one part");
        let worn = worn_of(&[(BodyKind::Planet, Some(r"skies\x\shaders\wear_test_planet".into())), (BodyKind::Ring, Some(r"skies\x\shaders\wear_test_planet".into()))]);
        assert!(worn.parts[0].is_some() && worn.parts[1].is_none(), "a planet's part is no ring's");
        assert_eq!(worn.missing, [r"skies\x\shaders\wear_test_planet"]);
    }

    /// The tests share the process's one store.
    static ONE: Mutex<()> = Mutex::new(());

    fn alone() -> std::sync::MutexGuard<'static, ()> {
        ONE.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A planet's part, read, on a card ahead of `at`.
    fn read(shader: &str, at: [f32; 3]) -> Prepared {
        let corners = card(at, 10f32.to_radians().tan());
        let rgba = disc(64, 64, 0.4);
        let picture = Picture { corners: &corners, rgba: &rgba, width: 64, height: 64 };
        prepare(shader, &picture, Look::default()).expect("a part")
    }

    fn origin(model: u32, part: u8) -> Origin {
        Origin { model, section: 0, part }
    }

    /// The survey and the replacement set are the camera's sky of this map:
    /// two skies keep their own parts whatever the load order, a leaf shared
    /// by two skies' art is not one part, a new map leaves nothing of the
    /// last (a map with no sky included), and a sky with no parts has none.
    #[test]
    fn the_survey_is_the_cameras_sky_of_this_map() {
        let _one = alone();
        let (a, b) = (r"skies\a\shaders\moon", r"skies\b\shaders\moon");
        begin_map(1);
        begin_model(10);
        offer_prepared(origin(10, 3), a, read(a, dir(100.0, 20.0)));
        begin_model(20);
        offer_prepared(origin(20, 3), b, read(b, dir(250.0, 40.0)));
        // Until the camera says, the sky loaded last.
        assert_eq!(surveyed().iter().map(|p| p.shader.as_str()).collect::<Vec<_>>(), [b]);
        assert!(select(10) && !select(10), "a change is said once");
        assert_eq!(surveyed().iter().map(|p| p.shader.as_str()).collect::<Vec<_>>(), [a], "load order decides nothing");
        // Another sky's moon is not this sky's, whatever the leaf.
        assert_eq!(replacement(r"SKIES/a/shaders/Moon", BodyKind::Moon).as_deref(), Some(a));
        assert!(replacement(b, BodyKind::Moon).is_none());
        assert_eq!(replacement("moon", BodyKind::Moon).as_deref(), Some(a), "a bare leaf by this sky's one part");
        assert!(replacement(a, BodyKind::Ring).is_none(), "of its own kind");
        select(20);
        assert!(replacement(a, BodyKind::Moon).is_none());
        assert_eq!(replacement(b, BodyKind::Moon).as_deref(), Some(b));
        // Two parts of one sky with one leaf: the whole name tells them apart,
        // and the bare leaf is no longer one part.
        let c = r"skies\c\shaders\moon";
        offer_prepared(origin(20, 4), c, read(c, dir(300.0, 10.0)));
        assert_eq!(replacement(c, BodyKind::Moon).as_deref(), Some(c));
        assert_eq!(replacement(b, BodyKind::Moon).as_deref(), Some(b));
        assert!(replacement("moon", BodyKind::Moon).is_none(), "the leaf alone is ambiguous");
        // A sky model that offered nothing is a sky with no part.
        begin_model(30);
        select(30);
        assert!(surveyed().is_empty() && replacement(b, BodyKind::Moon).is_none());
        // The next map leaves nothing of this one's.
        begin_map(2);
        assert!(surveyed().is_empty() && replacement(a, BodyKind::Moon).is_none() && replacement(b, BodyKind::Moon).is_none());
        assert!(worn_of(&[(BodyKind::Moon, Some(a.into()))]).parts[0].is_none());
    }

    /// A preset of one moon wearing `shader`, placed from the survey.
    fn moon_preset(shader: &str) -> Pending {
        let yaml = format!("format: 1\nlabel: t\nbodies:\n  - kind: moon\n    art: {{shader: '{shader}'}}\n");
        Pending { preset: SkyPreset::parse(&yaml).expect("a preset"), own: true, edits: Vec::new(), generation: Some(40) }
    }

    /// A sky model's load is one immutable result per map load and model:
    /// nothing it offers is surveyed, worn or turned into bodies until the
    /// whole of it commits, a sky that offers nothing publishes its
    /// emptiness (the last sky's bodies do not stay), and the cached sky
    /// that returns brings its bodies back.
    #[test]
    fn a_sky_model_commits_whole_and_an_empty_sky_clears_the_bodies() {
        let _one = alone();
        let a = r"skies\a\shaders\moon";
        sky_bodies::set_bodies(&[]);
        begin_map(40);
        set_preset(Some(moon_preset(a)));
        assert!(begin_model_in(40, 1));
        assert!(offer_prepared_in(40, origin(1, 0), a, read(a, dir(100.0, 20.0))));
        assert!(surveyed().is_empty() && sky_bodies::placed().is_empty(), "a half-read sky publishes nothing");
        assert!(commit_model_in(40, 1, false));
        assert_eq!(surveyed().len(), 1);
        assert_eq!(sky_bodies::placed().len(), 1, "the whole sky's body is in force at once");
        // The camera cuts to a sky that offered nothing: its emptiness is published.
        assert!(begin_model_in(40, 2) && commit_model_in(40, 2, false));
        assert!(select(2));
        assert!(surveyed().is_empty());
        assert!(sky_bodies::placed().is_empty(), "no body of the last sky stays over an empty one");
        // The cached sky comes back with no fresh offer.
        assert!(select(1));
        assert_eq!(sky_bodies::placed().len(), 1);
        sky_bodies::set_bodies(&[]);
        begin_map(41);
    }

    /// A load that a newer map load replaced offers nothing, commits nothing
    /// and leaves nothing in force; a preset made for one map load does not
    /// resolve from another's survey.
    #[test]
    fn a_stale_job_publishes_nothing() {
        let _one = alone();
        let a = r"skies\a\shaders\moon";
        sky_bodies::set_bodies(&[]);
        begin_map(50);
        assert!(begin_model_in(50, 1));
        begin_map(51);
        assert!(!offer_prepared_in(50, origin(1, 0), a, read(a, dir(100.0, 20.0))), "the old load's offer is refused");
        assert!(!commit_model_in(50, 1, false), "and so is its commit");
        assert!(!begin_model_in(50, 2));
        assert!(surveyed().is_empty() && replacement(a, BodyKind::Moon).is_none());
        // Map 52 holds a moon; a preset made for map 53 (still to begin) does not read it.
        begin_map(52);
        assert!(begin_model_in(52, 1) && offer_prepared_in(52, origin(1, 0), a, read(a, dir(100.0, 20.0))) && commit_model_in(52, 1, false));
        set_preset(Some(Pending { generation: Some(53), ..moon_preset(a) }));
        assert!(sky_bodies::placed().is_empty(), "the next map's preset does not read this map's survey");
        begin_map(53);
        assert!(sky_bodies::placed().is_empty(), "and its own sky is empty until it loads");
        assert!(begin_model_in(53, 1) && offer_prepared_in(53, origin(1, 0), a, read(a, dir(100.0, 20.0))) && commit_model_in(53, 1, false));
        assert_eq!(sky_bodies::placed().len(), 1);
        sky_bodies::set_bodies(&[]);
        begin_map(54);
    }

    /// An explicit set of bodies supersedes the preset still waiting for the
    /// sky: a part that arrives later never writes over it.
    #[test]
    fn an_explicit_override_supersedes_the_pending_preset() {
        let _one = alone();
        let a = r"skies\a\shaders\moon";
        sky_bodies::set_bodies(&[]);
        begin_map(40);
        set_preset(Some(moon_preset(a)));
        let own = sky3d::Body::of(BodyKind::Planet);
        sky_bodies::set_bodies(std::slice::from_ref(&own));
        assert!(begin_model_in(40, 1) && offer_prepared_in(40, origin(1, 0), a, read(a, dir(100.0, 20.0))) && commit_model_in(40, 1, false));
        assert_eq!(sky_bodies::wanted(), [own], "the late offer did not resolve the preset over the edit");
        assert!(donor_seed().is_none(), "the preset is gone");
        sky_bodies::set_bodies(&[]);
        begin_map(41);
    }

    /// A donor sky (a `sky ` tag Studio copied into a custom map for a
    /// preset's art) is never the camera's: its parts follow the camera's
    /// own sky's in the survey and are the art a body wears by their whole
    /// name when the camera's sky lacks it, and the camera's own part of a
    /// name wins. A new map has none.
    #[test]
    fn a_donor_skys_parts_are_the_art_the_cameras_sky_lacks() {
        let _one = alone();
        let (own, art, shared) = (r"skies\own\shaders\moon", r"skies\halo\shaders\coag_moon2", r"skies\halo\shaders\moon");
        begin_map(1);
        begin_model(10);
        offer_prepared(origin(10, 0), own, read(own, dir(100.0, 20.0)));
        begin_model(20);
        offer_prepared(origin(20, 0), art, read(art, dir(200.0, 30.0)));
        offer_prepared(origin(20, 1), shared, read(shared, dir(300.0, 40.0)));
        mark_donor(20);
        // The donor is not the camera's sky, loaded last or not.
        select(10);
        let names = |v: Vec<SurveyPart>| v.into_iter().map(|p| p.shader).collect::<Vec<_>>();
        assert_eq!(names(surveyed()), [own, art, shared], "the camera's sky first, then the donor's");
        assert!(in_donor(art) && !in_donor(own));
        // A body wears the donor's art by its whole name; the bare leaf and
        // another sky's name it does not match.
        assert_eq!(replacement(art, BodyKind::Moon).as_deref(), Some(art));
        assert!(replacement("coag_moon2", BodyKind::Moon).is_none(), "a leaf alone does not reach a donor");
        assert!(worn_of(&[(BodyKind::Moon, Some(art.into()))]).parts[0].is_some());
        // Without a mark the sky loaded last is the camera's, and it is not a donor.
        begin_map(2);
        begin_model(10);
        offer_prepared(origin(10, 0), own, read(own, dir(100.0, 20.0)));
        begin_model(20);
        offer_prepared(origin(20, 0), art, read(art, dir(200.0, 30.0)));
        mark_donor(20);
        assert_eq!(names(surveyed()).first().map(String::as_str), Some(own), "a donor loaded last is not the active sky");
        begin_map(3);
        assert!(surveyed().is_empty() && !in_donor(art));
    }

    /// The replacement set is resolved before anything is hidden: a body
    /// whose source the camera's sky does not offer (it was never offered:
    /// its picture did not read, or the sky is another) is not in force, so
    /// it draws, shades and eclipses nothing and the original part stays; a
    /// body whose part is offered is, with the part's whole name as its
    /// source (which the sky draw leaves out); and a switch to another sky
    /// and back takes it out and puts it back.
    #[test]
    fn a_body_is_in_force_only_with_a_part_that_read() {
        let _one = alone();
        let a = r"skies\a\shaders\moon";
        begin_map(5);
        begin_model(1);
        let mut moon = sky3d::Body::of(BodyKind::Moon);
        moon.source = Some(a.to_uppercase().replace('\\', "/"));
        let bare = sky3d::Body::of(BodyKind::Planet);
        // A part whose picture draws nothing is not offered.
        let blank = vec![0u8; 64 * 64 * 4];
        let corners = card(dir(100.0, 20.0), 10f32.to_radians().tan());
        let picture = Picture { corners: &corners, rgba: &blank, width: 64, height: 64 };
        assert!(prepare(a, &picture, Look::default()).is_err_and(|e| e.contains("draws nothing")));
        let none = sky_bodies::resolved(&[moon.clone(), bare.clone()]);
        assert_eq!(none.len(), 1, "only the body with no source is its own: {none:?}");
        assert_eq!(none[0].kind, BodyKind::Planet);
        // Offered: in force, its source the whole name.
        offer_prepared(origin(1, 0), a, read(a, dir(100.0, 20.0)));
        let got = sky_bodies::resolved(&[moon.clone()]);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].source.as_deref(), Some(a));
        assert!(sky_bodies::names_part(&[got[0].source.clone().unwrap()], r"Skies/a/Shaders/Moon"), "the sky draw leaves out that part");
        assert!(!sky_bodies::names_part(&[got[0].source.clone().unwrap()], r"skies\b\shaders\moon"), "and no other directory's");
        // The camera's sky changes to one without it, and back.
        begin_model(2);
        select(2);
        assert!(sky_bodies::resolved(&[moon.clone()]).is_empty(), "a sky with no such part: no body, the original part stays");
        select(1);
        assert_eq!(sky_bodies::resolved(&[moon]).len(), 1);
        begin_map(6);
    }

    /// A translucent part (no texel over alpha 126: Sanctuary's ring art)
    /// is read at its own opacity and displays at its authored alpha.
    #[test]
    fn a_translucent_part_is_read_by_its_opacity_and_drawn_at_its_alpha() {
        let c = dir(200.0, 15.0);
        let corners = card(c, 10f32.to_radians().tan());
        let mut rgba = disc(64, 64, 0.4);
        for t in rgba.chunks_exact_mut(4) {
            if t[3] == 255 {
                t[3] = 100;
            }
        }
        let picture = Picture { corners: &corners, rgba: &rgba, width: 64, height: 64 };
        let read = prepare(r"skies\test\shaders\test_planet", &picture, Look::default()).expect("read at its own opacity");
        assert!(read.survey().coverage > 0.3, "the survey sees the disc: {}", read.survey().coverage);
        assert_eq!(read.rgba.chunks_exact(4).map(|t| t[3]).max(), Some(100), "it displays at the authored alpha");
    }

    /// A half-lit disc is placed where the disc is, not where its lit half
    /// is: the survey-to-part path fits the limb, and a part's body does not
    /// sit 0.42 radii off.
    #[test]
    fn a_half_lit_moon_is_placed_on_its_disc() {
        let c = dir(200.0, 15.0);
        let corners = card(c, 10f32.to_radians().tan());
        let (w, h) = (64u32, 64u32);
        let mut rgba = disc(w, h, 0.4);
        for y in 0..h {
            for x in 0..w {
                // The picture's right half is dark and clear.
                if x >= w / 2 {
                    rgba[((y * w + x) * 4) as usize + 3] = 0;
                }
            }
        }
        let picture = Picture { corners: &corners, rgba: &rgba, width: w, height: h };
        let read = prepare(r"skies\test\shaders\test_moon", &picture, Look::default()).expect("a half-lit moon");
        let centre = unit(read.frame().centre);
        let off = dot(centre, unit(c)).clamp(-1.0, 1.0).acos().to_degrees();
        // The disc is 8 degrees in radius: its lit half's centroid is 3.4 off;
        // the limb fit is within two of the survey's samples (about 0.8
        // degrees apart here).
        assert!(off < 1.5, "the body is {off} degrees off the disc's middle");
    }

    /// A painted part that is no body (a carrier card) is surveyed by its
    /// own triangles and where its picture draws, so a far item can stand
    /// where it was painted and as big (`sky_light::far::resolve`).
    #[test]
    fn a_painted_far_part_is_surveyed_by_where_it_draws() {
        let c = dir(120.0, 25.0);
        let corners = card(c, 8f32.to_radians().tan());
        let rgba = disc(64, 64, 0.25);
        let picture = Picture { corners: &corners, rgba: &rgba, width: 64, height: 64 };
        let s = far_survey(r"scenarios\skies\solo\deltatemple\shaders\capital_ship", &picture).expect("surveyed");
        assert_eq!(s.directions.len(), corners.len());
        assert!(!s.drawn.is_empty(), "the disc draws");
        let sum = s.drawn.iter().fold([0.0f32; 3], |a, d| [a[0] + d[0], a[1] + d[1], a[2] + d[2]]);
        let mean = unit(sum);
        assert!(dot(mean, c) > 0.999, "the drawn directions centre on the card: {mean:?}");
        let blank = [0u8; 16];
        let none = Picture { corners: &corners, rgba: &blank, width: 0, height: 2 };
        assert!(far_survey("x", &none).is_err());
    }

    /// A preset with the carrier item replacing `CARRIER_PART`.
    const CARRIER_PART: &str = r"scenarios\skies\solo\deltatemple\shaders\capital_ship";

    fn carrier_preset() -> Pending {
        let yaml = format!(
            "format: 1\nlabel: t\nfar:\n  - source: {{model: 'ship\\capital_ship'}}\n    from_map: 05a\n    replaces: ['{CARRIER_PART}']\n    place: survey\n"
        );
        Pending { preset: SkyPreset::parse(&yaml).expect("a preset"), own: true, edits: Vec::new(), generation: Some(60) }
    }

    fn offer_carrier(model: u32) {
        let c = dir(120.0, 25.0);
        let corners = card(c, 8f32.to_radians().tan());
        let rgba = disc(64, 64, 0.25);
        let picture = Picture { corners: &corners, rgba: &rgba, width: 64, height: 64 };
        assert!(offer_far_survey_in(60, origin(model, 1), CARRIER_PART, &picture, None));
    }

    /// A level of two skies, the carrier painted only by the second: the
    /// far item resolves at load for the second sky whichever sky is in
    /// force, is hidden-for and drawn by that sky only, and the first sky
    /// (a cinematic's) has none.
    #[test]
    fn a_far_item_resolves_for_the_sky_that_paints_it_not_only_the_one_in_force() {
        let _one = alone();
        sky_bodies::set_bodies(&[]);
        begin_map(60);
        set_preset(Some(carrier_preset()));
        // Sky 1 (the intro's) paints none; sky 2 paints the carrier.
        assert!(begin_model_in(60, 1) && commit_model_in(60, 1, false));
        assert!(begin_model_in(60, 2));
        offer_carrier(2);
        assert!(commit_model_in(60, 2, false));
        // Sky 1 is the one in force, as at the map's load.
        select(1);
        let epoch = map_loaded();
        assert!(crate::sky_far::wanted_for(epoch).iter().any(|(m, _)| *m == 2), "resolved at load for sky 2");
        assert!(crate::sky_far::items_of(epoch, 1).is_empty(), "sky 1 draws none");
        assert_eq!(crate::sky_far::items_of(epoch, 2).len(), 1, "sky 2 draws it");
        assert!(!crate::sky_far::hides_in(epoch, 1, CARRIER_PART), "sky 1 hides nothing");
        assert!(crate::sky_far::hides_in(epoch, 2, CARRIER_PART), "sky 2's painted carrier is hidden");
        assert!(far_refusals().is_empty(), "a sky of the level paints it");
        begin_map(61);
    }

    /// A preset's seed sky loaded as a donor that is also the level's sky in
    /// force (05a's temple sky, which paints the carrier) resolves its far
    /// items: the carrier draws there and its painted part is hidden.
    #[test]
    fn a_donor_sky_in_force_resolves_the_far_item_it_paints() {
        let _one = alone();
        sky_bodies::set_bodies(&[]);
        begin_map(60);
        set_preset(Some(carrier_preset()));
        assert!(begin_model_in(60, 1) && commit_model_in(60, 1, false));
        assert!(begin_model_in(60, 2));
        offer_carrier(2);
        assert!(commit_model_in(60, 2, true));
        select(2);
        let epoch = map_loaded();
        assert_eq!(crate::sky_far::items_of(epoch, 2).len(), 1, "the donor in force draws it");
        assert!(crate::sky_far::hides_in(epoch, 2, CARRIER_PART));
        assert!(crate::sky_far::items_of(epoch, 1).is_empty());
        assert!(far_refusals().is_empty(), "{:?}", far_refusals());
        begin_map(61);
    }

    /// An item no sky of the level paints is refused, naming the skies.
    #[test]
    fn a_far_item_no_sky_paints_is_refused_naming_the_skies() {
        let _one = alone();
        sky_bodies::set_bodies(&[]);
        begin_map(60);
        set_preset(Some(carrier_preset()));
        assert!(begin_model_in(60, 1) && commit_model_in(60, 1, false));
        assert!(begin_model_in(60, 2) && commit_model_in(60, 2, false));
        let said = far_refusals();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("paints none") && said[0].contains("1, 2"), "{said:?}");
        assert!(crate::sky_far::wanted_for(map_loaded()).is_empty());
        begin_map(61);
    }

    /// The trail keeps a skipped undrawn part with its reason and an offered
    /// far part, per sky model, and the report carries both; a map begun
    /// clears it.
    #[test]
    fn the_trail_records_a_skipped_part_with_its_reason_and_an_offered_far_part() {
        let _one = alone();
        sky_bodies::set_bodies(&[]);
        begin_map(60);
        set_preset(Some(carrier_preset()));
        assert!(begin_model_in(60, 2));
        let part = |part: u8, kind, drawn, offered, why: &str| TrailPart {
            origin: origin(2, part),
            shader: CARRIER_PART.into(),
            kind,
            drawn,
            offered,
            why: why.into(),
        };
        assert!(note_part(Some(60), part(0, "ring", false, "skipped", "not drawn")));
        assert!(note_part(Some(60), part(1, "far", true, "far_survey", "")));
        assert!(!note_part(Some(59), part(2, "none", true, "skipped", "stale load")), "a stale load is dropped");
        offer_carrier(2);
        assert!(commit_model_in(60, 2, false));
        let report = parts_report();
        let sky = &report["sky_parts"][0];
        assert_eq!(sky["model"], 2);
        assert_eq!(sky["committed"], true);
        assert_eq!(sky["parts"].as_array().map(Vec::len), Some(2));
        assert_eq!(sky["parts"][0]["offered"], "skipped");
        assert_eq!(sky["parts"][0]["why"], "not drawn");
        assert_eq!(sky["parts"][1]["offered"], "far_survey");
        assert_eq!(sky["parts"][1]["kind"], "far");
        let item = &report["far"]["models"][0]["items"][0];
        assert_eq!(item["name"], "ship\\capital_ship");
        assert_eq!(item["placed"], true);
        begin_map(61);
        assert!(parts_report()["sky_parts"].as_array().is_some_and(Vec::is_empty), "a new map clears the trail");
    }
}
