//! The painted stars of a game's sky go with the day under Dynamic lighting
//! (docs/engine/native-render/lighting/day-night.md, "How it works").
//!
//! The stars are not a part of their own: Coagulation's `coag_stars` is one
//! picture of stars on the blue that is its sky by day. So the part keeps
//! drawing and its picture changes: by day one with the stars taken out
//! ([`without_stars`]), by night the picture as it is, and between the two
//! both, each by its share ([`split`]).

use native_render::look::Stage;
use native_render::object_state::DrawState;
use wgpu::{BlendComponent, BlendFactor, BlendOperation, BlendState};

use super::*;

/// The sun's height, degrees, from which no painted star shows.
pub const NONE_DEGREES: f32 = -4.0;
/// The sun's height, degrees, from which all of them do.
pub const ALL_DEGREES: f32 = -12.0;

/// How far round a texel its ground is looked for, in texels: over the
/// radius of the largest painted star, Ascension's.
const ROUND: usize = 4;
/// How much brighter than the ground round it a texel of a star is, of 255.
const OVER: u32 = 3;

/// How much of the stars shows with the sun `degrees` up, 0 to 1.
pub fn share(degrees: f32) -> f32 {
    let t = ((NONE_DEGREES - degrees) / (NONE_DEGREES - ALL_DEGREES)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// [`share`] under the live sun. `None` leaves the sky as it is painted: no
/// sun is noted, or the level is a station or a ship, where no day hides them.
pub(super) fn share_now() -> Option<f32> {
    if native_render::day_cycle::world().kind == native_render::day_cycle::Kind::Fixed {
        return None;
    }
    let tag = native_render::sun_live::noted_tag()?;
    let up = native_render::sun_live::light(tag).to_sun[2].clamp(-1.0, 1.0);
    Some(share(up.asin().to_degrees()))
}

/// Whether the part drawn by the shader named `shader` is painted stars that
/// go with the day. Not the game's stars of space, which have no air before
/// them, nor a part of a level's own sky, which has its own keys.
pub fn goes_with_the_day(shader: &str) -> bool {
    let path = shader.replace('/', "\\").to_ascii_lowercase();
    native_render::sky_bodies::names_stars(&path) && !path.contains("\\space\\") && !path.contains("\\sky\\own\\")
}

/// The image a star part draws by day: which stage samples it, and which of
/// that stage's images it is ([`PlannedDraw::frames`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Day {
    pub part: u8,
    pub stage: usize,
    pub image: u32,
}

/// `image` with what is brighter than the ground round it given that
/// ground's colour, and levels made from it.
pub fn without_stars(image: &Image) -> Image {
    let (w, h) = (image.width as usize, image.height as usize);
    let texel = |x: usize, y: usize| -> [u8; 4] {
        let at = (y * w + x) * 4;
        std::array::from_fn(|c| image.rgba[at + c])
    };
    let luma = |t: [u8; 4]| 54 * u32::from(t[0]) + 183 * u32::from(t[1]) + 19 * u32::from(t[2]);
    let mut out = image.rgba.clone();
    let mut near = Vec::with_capacity((2 * ROUND + 1).pow(2));
    for y in 0..h {
        for x in 0..w {
            near.clear();
            // The picture tiles.
            for dy in 0..=2 * ROUND {
                for dx in 0..=2 * ROUND {
                    near.push(texel((x + w * ROUND + dx - ROUND) % w, (y + h * ROUND + dy - ROUND) % h));
                }
            }
            let middle = near.len() / 2;
            let (_, ground, _) = near.select_nth_unstable_by_key(middle, |t| luma(*t));
            if luma(texel(x, y)) > luma(*ground) + OVER * 256 {
                let at = (y * w + x) * 4;
                out[at..at + 3].copy_from_slice(&ground[..3]);
            }
        }
    }
    let mut levels = Vec::with_capacity(image.mips.len());
    let (mut size, mut last) = ([w, h], out.clone());
    for _ in &image.mips {
        let (next, half) = halved(&last, size);
        levels.push(next.clone());
        (size, last) = (half, next);
    }
    Image::from_rgba(image.width, image.height, out, levels)
}

fn halved(rgba: &[u8], [w, h]: [usize; 2]) -> (Vec<u8>, [usize; 2]) {
    let half = [(w / 2).max(1), (h / 2).max(1)];
    let mut out = Vec::with_capacity(half[0] * half[1] * 4);
    for y in 0..half[1] {
        for x in 0..half[0] {
            for c in 0..4 {
                let sum: u32 = [(0, 0), (1, 0), (0, 1), (1, 1)]
                    .iter()
                    .map(|(dx, dy)| u32::from(rgba[((2 * y + dy).min(h - 1) * w + (2 * x + dx).min(w - 1)) * 4 + c]))
                    .sum();
                out.push(((sum + 2) / 4) as u8);
            }
        }
    }
    (out, half)
}

/// Gives each star part of section `section` its picture without stars, as
/// one more image of the stage that samples it. The parts that got one.
pub(super) fn offer(
    opened: &mut Opened,
    lit: &mut LitModelInput,
    section: u16,
    parts: &[(u8, u32, u8)],
    names: &[(u32, String)],
) -> Vec<Day> {
    let mut out = Vec::new();
    for &(part, shader, _) in parts {
        let Some((_, name)) = names.iter().find(|(id, n)| *id == shader && goes_with_the_day(n)) else { continue };
        let programs: Vec<usize> = lit
            .layers
            .iter()
            .filter(|l| l.layer == LAYER && l.section == section && l.part == part)
            .flat_map(|l| l.passes.iter().flat_map(|p| p.implementations.iter().flatten().map(|&(program, _)| program)))
            .collect();
        match picture(opened, lit, &programs) {
            Ok((stage, image)) => out.push(Day { part, stage, image }),
            Err(why) => logging::warn!(target: "native_objects", "{name}: {why}; its stars show by day too"),
        }
    }
    out
}

/// The stage of `programs` that samples the part's own picture and the image
/// the one without stars is put at.
fn picture(opened: &mut Opened, lit: &mut LitModelInput, programs: &[usize]) -> Result<(usize, u32), String> {
    let stand_in = |id: TagId| {
        opened
            .map
            .tags()
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| t.name.as_deref())
            .is_some_and(|n| n.contains("default_bitmaps"))
    };
    let mut found = None;
    for &at in programs {
        let program = lit.programs.get(at).ok_or("it has no program")?;
        let stages = &program.pass.program.stages;
        let own = (0..4).find_map(|n| match stages[n] {
            Stage::Bitmap { bitmap, image } if program.pass.program.dims[n].is_some() && !stand_in(bitmap) => {
                Some((n, bitmap, image))
            }
            _ => None,
        });
        let own = own.ok_or("no stage of it samples a picture of its own")?;
        if found.is_some_and(|was| was != own) {
            return Err("its passes sample different pictures".into());
        }
        found = Some(own);
    }
    let (stage, bitmap, image) = found.ok_or("it has no pass")?;
    let mut images: Vec<Image> =
        (0..).map_while(|i| native_render::load::decode_image(&mut opened.map, &mut opened.raw.0, bitmap, i)).collect();
    let clean = without_stars(images.get(image as usize).ok_or("its picture does not decode")?);
    let day = images.len() as u32;
    images.push(clean);
    for &at in programs {
        let frames = &mut lit.programs[at].frames[stage];
        if frames.is_empty() {
            *frames = images.clone();
        } else if frames.len() != images.len() {
            return Err("its picture moves".into());
        }
    }
    Ok((stage, day))
}

/// One of the draws a star part is drawn with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Share {
    pub state: DrawState,
    /// With the picture that has no stars.
    pub day: bool,
}

/// The draws of a star part planned with `state`, with `share` of its stars.
/// Between day and night they are two that add up: `share` of the picture as
/// it is over what is behind, then the rest of the one without stars.
pub fn split(state: DrawState, share: f32) -> Result<Vec<Share>, String> {
    if share >= 1.0 {
        return Ok(vec![Share { state, day: false }]);
    }
    if share <= 0.0 {
        return Ok(vec![Share { state, day: true }]);
    }
    let replace =
        BlendComponent { src_factor: BlendFactor::One, dst_factor: BlendFactor::Zero, operation: BlendOperation::Add };
    let was = state.blend.unwrap_or(BlendState { color: replace, alpha: replace });
    if was.color.src_factor != BlendFactor::One || was.color.operation != BlendOperation::Add {
        return Err(format!("its stars cannot fade: it is laid with {:?}", was.color));
    }
    let part = |much: f32, color, alpha| DrawState {
        blend: Some(BlendState { color: BlendComponent { src_factor: BlendFactor::Constant, ..color }, alpha }),
        blend_constant: [f64::from(much).to_bits(); 4],
        ..state
    };
    let add = BlendComponent {
        src_factor: BlendFactor::Constant,
        dst_factor: BlendFactor::One,
        operation: BlendOperation::Add,
    };
    let kept =
        BlendComponent { src_factor: BlendFactor::Zero, dst_factor: BlendFactor::One, operation: BlendOperation::Add };
    Ok(vec![
        Share { state: part(share, was.color, was.alpha), day: false },
        Share { state: part(1.0 - share, add, kept), day: true },
    ])
}

/// `draws` with those of the star parts ([`Section::day`]) at `share`.
/// `None` when they are the same.
pub(super) fn drawn(draws: &[(u32, PlannedDraw)], sections: &[Section], share: f32) -> Option<Vec<(u32, PlannedDraw)>> {
    let day =
        |key: (u16, u8)| sections.iter().find(|s| s.index == key.0)?.day.iter().find(|d| d.part == key.1).copied();
    if share >= 1.0 || !draws.iter().any(|(_, d)| day(d.key).is_some()) {
        return None;
    }
    let mut out = Vec::with_capacity(draws.len() + 1);
    for (model, draw) in draws {
        let Some(day) = day(draw.key) else {
            out.push((*model, draw.clone()));
            continue;
        };
        let shares = split(draw.state, share).unwrap_or_else(|why| {
            logging::warn_once!(target: "native_objects", key: "sky stars: split", "sky part {:?}: {why}; they go at once", draw.key);
            vec![Share { state: draw.state, day: share < 0.5 }]
        });
        out.extend(shares.into_iter().map(|s| {
            let mut draw = draw.clone();
            draw.state = s.state;
            if s.day {
                draw.frames[day.stage] = Some(day.image);
            }
            (*model, draw)
        }));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stars_come_between_four_and_twelve_degrees_under() {
        assert_eq!([90.0, 10.0, 0.0, NONE_DEGREES].map(share), [0.0; 4]);
        assert_eq!([ALL_DEGREES, -30.0, -90.0].map(share), [1.0; 3]);
        assert!((share(-8.0) - 0.5).abs() < 1e-6);
        assert!(share(-6.0) < share(-7.0) && share(-7.0) < share(-9.0));
    }

    #[test]
    fn a_games_painted_stars_go_with_the_day_and_no_others() {
        assert!(goes_with_the_day(r"scenarios\skies\multi\halo\coagulation\shaders\coag_stars"));
        assert!(goes_with_the_day("scenarios/skies/solo/deltacontrolroom/shaders/dcr_stars"));
        assert!(!goes_with_the_day(r"scenarios\skies\generic\space\shaders\space_stars_twinkle"), "space has no day");
        assert!(
            !goes_with_the_day(r"levels\creek\sky\own\shaders\coag-stars\coag_stars"),
            "a level's own sky has its keys"
        );
        assert!(!goes_with_the_day(r"scenarios\skies\multi\halo\coagulation\shaders\coag_moon"));
    }

    /// The blue stays where a star was, and the levels are of the new one.
    #[test]
    fn a_picture_loses_its_stars_and_keeps_its_ground() {
        let blue = [0u8, 72, 197, 255];
        let mut rgba: Vec<u8> = blue.repeat(32 * 32);
        for (x, y) in [(0, 0), (9, 9), (10, 9), (9, 10), (10, 10), (31, 17)] {
            rgba[(y * 32 + x) * 4..][..4].copy_from_slice(&[255, 255, 255, 255]);
        }
        let clean = without_stars(&Image::from_rgba(32, 32, rgba, vec![vec![255; 16 * 16 * 4], vec![255; 8 * 8 * 4]]));
        assert_eq!(clean.rgba, blue.repeat(32 * 32));
        assert_eq!(clean.mips, vec![blue.repeat(16 * 16), blue.repeat(8 * 8)]);
    }

    #[test]
    fn a_gradient_is_not_taken_for_stars() {
        let rgba: Vec<u8> = (0..32u8).flat_map(|y| [y * 2, y * 2, 80, 255].repeat(32)).collect();
        let image = Image::from_rgba(32, 32, rgba.clone(), Vec::new());
        let clean = without_stars(&image);
        let changed = clean.rgba.chunks_exact(4).zip(rgba.chunks_exact(4)).enumerate().filter(|(_, (a, b))| a != b);
        assert!(
            changed.map(|(n, _)| n / 32).all(|row| !(ROUND..32 - ROUND).contains(&row)),
            "only where the picture meets itself"
        );
    }

    /// Retail draws what was planned, whatever the sun does; Dynamic takes
    /// the other draws, when the stars have any.
    #[test]
    fn retail_keeps_its_stars_at_noon_and_dynamic_does_not() {
        use gfx::external::Lighting;
        let (night, day) = ([1, 2, 3], [1, 9, 3]);
        for lighting in [Lighting::Retail, Lighting::RelightOn, Lighting::RelightOff] {
            assert_eq!(shown(&night, Some(&day), lighting), night);
        }
        assert_eq!(shown(&night, Some(&day), Lighting::Dynamic), day);
        assert_eq!(shown(&night, None, Lighting::Dynamic), night);
    }

    fn over(dst: BlendFactor) -> DrawState {
        let state = native_render::object_state::resolve(&[], &sky_states(), None).unwrap();
        let color = BlendComponent { src_factor: BlendFactor::One, dst_factor: dst, operation: BlendOperation::Add };
        DrawState { blend: Some(BlendState { color, alpha: color }), ..state }
    }

    /// What `shares` make of one channel: `night` and `day` the two pictures'
    /// colour there, `alpha` theirs, over `behind`.
    fn laid(shares: &[Share], [night, day, alpha, behind]: [f64; 4]) -> f64 {
        shares.iter().fold(behind, |was, s| {
            let blend = s.state.blend.unwrap().color;
            let k = f64::from_bits(s.state.blend_constant[0]);
            let by = |f| match f {
                BlendFactor::One => 1.0,
                BlendFactor::Zero => 0.0,
                BlendFactor::Constant => k,
                BlendFactor::OneMinusSrcAlpha => 1.0 - alpha,
                f => panic!("{f:?}"),
            };
            (if s.day { day } else { night }) * by(blend.src_factor) + was * by(blend.dst_factor)
        })
    }

    /// Over what is behind or added to it, the two draws make the mean of
    /// the two pictures and hide what is behind once.
    #[test]
    fn at_dusk_the_two_pictures_add_up() {
        for dst in [BlendFactor::OneMinusSrcAlpha, BlendFactor::One] {
            let state = over(dst);
            let of = |share: f32, at| laid(&split(state, share).unwrap(), at);
            for at in [[1.0, 0.3, 1.0, 0.2], [0.9, 0.0, 0.5, 0.4]] {
                let (day, night) = (of(0.0, at), of(1.0, at));
                for share in [0.25f32, 0.5, 0.9] {
                    let mean = day + (night - day) * f64::from(share);
                    assert!((of(share, at) - mean).abs() < 1e-6, "{dst:?} {share}");
                }
            }
        }
        let odd = DrawState { blend: Some(BlendState::ALPHA_BLENDING), ..over(BlendFactor::One) };
        assert!(split(odd, 0.5).unwrap_err().contains("SrcAlpha"));
        assert_eq!(split(odd, 0.0).unwrap(), vec![Share { state: odd, day: true }]);
    }
}
