//! A Halo 3 material's atmosphere as Halo 3's vertex stage takes it
//! (docs/games/h3/objects.md, "The sky's atmosphere").
//!
//! Halo 3 fogs a surface in its vertex shader from seven constants
//! (`c233`..`c238`, `c15`) built from one `skya` atmosphere setting. The
//! stored shader carries them ([`tags::h3_shader::Halo3Shader::atmosphere`])
//! and the sky's parts draw under them; Halo 2's fog stays the level's.
//!
//! | Retail (XEX) | Here |
//! |---|---|
//! | `0x82171968`: `shader_flags` bit 0 off, bit 1 the setting `custom_fog_setting_index` names, else the camera cluster's | [`selection`] |
//! | `0x82165860`: the camera cluster's setting, the first when the cluster names -1 | [`camera_setting`] |
//! | `0x8216c7d8`: the overridden sun's colour and direction | [`sun`] |
//! | `0x8216ca48`: the constants | [`constants`] |

use std::io::{Read, Seek};

use h3_map::tag::Struct;
use h3_map::{FourCc, H3Map, TagId};
use tags::h3_shader::Atmosphere;

use crate::{Result, invalid};

/// log2(e), the constant `0x82000a20` the betas are scaled by: the shader
/// takes `exp2(-tau)`.
const LOG2_E: f32 = std::f32::consts::LOG2_E;

/// One `skya` `atmosphere_settings` element: the fields the constants read
/// (`rayleigh_multiplier`, `mie_multiplier` and `de_saturation` are not
/// read on this path).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Setting {
    /// `flags`: bit 0 `enable_atmosphere`, bit 1 `override_real_sun_values`.
    pub flags: u16,
    pub pitch: f32,
    pub heading: f32,
    pub color: [f32; 3],
    pub intensity: f32,
    pub sea_level: f32,
    pub rayleigh_height_scale: f32,
    pub mie_height_scale: f32,
    pub sun_phase_function: f32,
    pub distance_bias: f32,
    pub max_fog_thickness: f32,
    pub beta_m: [f32; 3],
    pub beta_p: [f32; 3],
    pub beta_m_theta_prefix: [f32; 3],
    pub beta_p_theta_prefix: [f32; 3],
}

impl Setting {
    /// The setting element `s` of a decoded `skya`.
    pub fn read(s: &Struct) -> Self {
        let f = |n: &str| s.float(n).unwrap_or(0.0);
        let v = |n: &str| {
            let x = s.floats(n).unwrap_or(&[]);
            std::array::from_fn(|k| x.get(k).copied().unwrap_or(0.0))
        };
        Setting {
            flags: s.int("flags").unwrap_or(0) as u16,
            pitch: f("pitch"),
            heading: f("heading"),
            color: v("color"),
            intensity: f("intensity"),
            sea_level: f("sea_level"),
            // The definition's field name keeps Halo 3's spelling.
            rayleigh_height_scale: f("rayleign_height_scale"),
            mie_height_scale: f("mie_height_scale"),
            sun_phase_function: f("sun_phase_function"),
            distance_bias: f("distance_bias"),
            max_fog_thickness: f("max_fog_thickness"),
            beta_m: v("beta_m"),
            beta_p: v("beta_p"),
            beta_m_theta_prefix: v("beta_m_theta_prefix"),
            beta_p_theta_prefix: v("beta_p_theta_prefix"),
        }
    }
}

/// The sun an overriding setting names (`0x8216c7d8`): its colour scaled
/// so its luminance (sRGB/D65 Y) is `intensity`, and its direction from
/// `pitch` off the zenith and `heading` about it, in degrees.
pub fn sun(s: &Setting) -> ([f32; 3], [f32; 3]) {
    let [r, g, b] = s.color;
    let y = 0.212_656 * r + 0.715_158 * g + 0.072_185_6 * b;
    let k = if y == 0.0 { 0.0 } else { s.intensity / y };
    let (p, h) = (s.pitch.to_radians(), s.heading.to_radians());
    (
        [r * k, g * k, b * k],
        [h.cos() * p.sin(), h.sin() * p.sin(), p.cos()],
    )
}

/// The seven constants of setting `s` at weight 1 (`0x8216ca48`), or
/// `None` when it draws none: atmosphere not enabled, or the sun not
/// overridden (the real sun, the structure's, is not read here).
///
/// | Constant | Value |
/// |---|---|
/// | `c233` | sun direction (normalised; `(0, 0, -1)` when shorter than 1e-4), `distance_bias` |
/// | `c234` | sun colour / (`beta_m` + `beta_p`) per channel (all 0 if a sum is at most 1e-4), max(`max_fog_thickness`, 0.1) |
/// | `c235` | `beta_m` x log2(e), 1 + g |
/// | `c236` | `beta_p` x log2(e), `sea_level` |
/// | `c237` | `beta_m_theta_prefix`, `mie_height_scale` |
/// | `c238` | `beta_p_theta_prefix` x (1 - g^2), `rayleigh_height_scale` |
/// | `c15` | 2g in every lane |
///
/// g is `sun_phase_function`.
pub fn constants(s: &Setting) -> Option<Atmosphere> {
    if s.flags & 1 == 0 || s.flags & 2 == 0 {
        return None;
    }
    let (colour, dir) = sun(s);
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    let dir = if len < 1e-4 {
        [0.0, 0.0, -1.0]
    } else {
        dir.map(|x| x / len)
    };
    let sums: [f32; 3] = std::array::from_fn(|k| s.beta_m[k] + s.beta_p[k]);
    let sun: [f32; 3] = if sums.iter().any(|&x| x <= 1e-4) {
        [0.0; 3]
    } else {
        std::array::from_fn(|k| colour[k] / sums[k])
    };
    let g = s.sun_phase_function;
    let m = s.beta_m.map(|x| x * LOG2_E);
    let p = s.beta_p.map(|x| x * LOG2_E);
    let mie = s.beta_p_theta_prefix.map(|x| x * (1.0 - g * g));
    Some([
        [dir[0], dir[1], dir[2], s.distance_bias],
        [sun[0], sun[1], sun[2], s.max_fog_thickness.max(0.1)],
        [m[0], m[1], m[2], 1.0 + g],
        [p[0], p[1], p[2], s.sea_level],
        [
            s.beta_m_theta_prefix[0],
            s.beta_m_theta_prefix[1],
            s.beta_m_theta_prefix[2],
            s.mie_height_scale,
        ],
        [mie[0], mie[1], mie[2], s.rayleigh_height_scale],
        [2.0 * g; 4],
    ])
}

/// Which setting a render method draws under (`0x82171968`), from its
/// `shader_flags` and `custom_fog_setting_index`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    /// Bit 0 (`don_t_fog_me`): none.
    Off,
    /// Bit 1 (`use_custom_setting`): this setting at weight 1.
    Custom(i64),
    /// Neither: the settings blended about the camera's cluster, which
    /// takes its setting from the structure's atmosphere palette.
    Camera,
}

/// The selection of a render method with these flags and index.
pub fn selection(shader_flags: i64, custom_index: i64) -> Selection {
    if shader_flags & 1 != 0 {
        Selection::Off
    } else if shader_flags & 2 != 0 {
        Selection::Custom(custom_index)
    } else {
        Selection::Camera
    }
}

/// The setting a camera selection draws under (`0x82165860`): the camera's
/// cluster's `atmosphere_index` into its BSP's `atmosphere_palette`, and a
/// cluster at -1 takes the sky atmosphere's first setting. `palettes` is
/// each structure BSP's palette length; with every one empty no cluster
/// names an entry, so every view draws under setting 0 (Guardian's
/// `forest_base`, Valhalla's `haze_level`). `Err` names why it varies.
pub fn camera_setting(palettes: &[u32]) -> std::result::Result<i64, String> {
    match palettes.iter().position(|&n| n > 0) {
        None => Ok(0),
        Some(b) => Err(format!(
            "structure BSP {b} has an atmosphere palette of {}: the setting follows the camera's cluster, which a stored shader cannot",
            palettes[b]
        )),
    }
}

/// `sbsp +0x84`: the `atmosphere_palette` block's count.
const ATMOSPHERE_PALETTE: usize = 0x84;

/// Each structure BSP's `atmosphere_palette` length.
fn palettes<R: Read + Seek>(m: &mut H3Map<R>) -> Result<Vec<u32>> {
    let sbsp = FourCc::new("sbsp").ok_or_else(|| invalid("fourcc"))?;
    let mut out = Vec::new();
    for id in m.tags_of_group(sbsp) {
        let at = m.tag(id)?.vaddr;
        let b = m.read_tag_addr(at, ATMOSPHERE_PALETTE + 4)?;
        out.push(u32::from_be_bytes(b[ATMOSPHERE_PALETTE..ATMOSPHERE_PALETTE + 4].try_into().expect("four bytes")));
    }
    Ok(out)
}

/// The atmosphere render method `id` draws under, or `None` and why not
/// (named when it is a loss rather than Halo 3's own "none"). A camera
/// selection draws [`camera_setting`]'s: setting 0 on the Halo 3
/// multiplayer maps converted, whose clusters all name -1 with empty
/// palettes (Guardian's sky, `forest_base`).
pub fn of<R: Read + Seek>(
    m: &mut H3Map<R>,
    id: TagId,
) -> Result<(Option<Atmosphere>, Option<String>)> {
    let tag = m.read_typed(id)?;
    let flags = tag.root.int("shader_flags").unwrap_or(0);
    let index = tag.root.int("custom_fog_setting_index").unwrap_or(-1);
    let i = match selection(flags, index) {
        Selection::Off => return Ok((None, None)),
        Selection::Custom(i) => i,
        Selection::Camera => match camera_setting(&palettes(m)?) {
            Ok(i) => i,
            Err(why) => return Ok((None, Some(format!("its camera atmosphere: {why}")))),
        },
    };
    let skya = FourCc::new("skya").ok_or_else(|| invalid("fourcc"))?;
    let all = m.tags_of_group(skya);
    let [sky] = all.as_slice() else {
        return Ok((
            None,
            Some(format!(
                "its atmosphere setting {i}: the map has {} sky_atmosphere tags, not one",
                all.len()
            )),
        ));
    };
    let t = m.read_typed(*sky)?;
    let settings = t.root.block("atmosphere_settings").unwrap_or(&[]);
    // An index out of range draws none, as Halo 3's.
    let Some(s) = usize::try_from(i).ok().and_then(|i| settings.get(i)) else {
        return Ok((None, None));
    };
    let s = Setting::read(s);
    if s.flags & 1 != 0 && s.flags & 2 == 0 {
        return Ok((
            None,
            Some(format!(
                "its atmosphere setting {i}: the real sun (not overridden) is not read"
            )),
        ));
    }
    Ok((constants(&s), None))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Valhalla's `haze_skydome` (setting 1), as the disc holds it.
    fn haze_skydome() -> Setting {
        Setting {
            flags: 7,
            pitch: 45.0,
            heading: 25.0,
            color: [0.541_176, 0.584_314, 0.964_706],
            intensity: 5.0,
            sea_level: 0.0,
            rayleigh_height_scale: 150.0,
            mie_height_scale: 5.0,
            sun_phase_function: 0.1,
            distance_bias: 0.0,
            max_fog_thickness: 65536.0,
            beta_m: [0.000_825_049, 0.001_406_79, 0.002_964_09],
            beta_p: [0.001_721_18, 0.002_219_37, 0.003_153_44],
            beta_m_theta_prefix: [5.008_84e-5, 8.540_58e-5, 1.799_49e-4],
            beta_p_theta_prefix: [4.001_68e-4, 5.203_79e-4, 7.493_45e-4],
        }
    }

    fn near(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol * b.abs().max(1.0)
    }

    /// The sun's luminance is the intensity, its direction off the zenith.
    #[test]
    fn the_overridden_sun_has_the_intensity_as_luminance() {
        let (c, d) = sun(&haze_skydome());
        assert!(near(
            0.212_656 * c[0] + 0.715_158 * c[1] + 0.072_185_6 * c[2],
            5.0,
            1e-5
        ));
        for (x, y) in c.iter().zip([4.49, 4.85, 8.01]) {
            assert!(near(*x, y, 1e-2), "{c:?}");
        }
        for (x, y) in d.iter().zip([0.641, 0.299, 0.707]) {
            assert!((x - y).abs() < 1e-3, "{d:?}");
        }
    }

    /// Valhalla's sky setting gives the constants the XEX builds.
    #[test]
    fn valhalla_s_skydome_setting_gives_its_constants() {
        let a = constants(&haze_skydome()).expect("enabled and overridden");
        assert_eq!(a[0][3], 0.0);
        for (x, y) in a[1].iter().zip([1764.0, 1336.0, 1311.0, 65536.0]) {
            assert!(near(*x, y, 2e-3), "{:?}", a[1]);
        }
        assert!(near(a[2][3], 1.1, 1e-6) && near(a[2][0], 0.000_825_049 * LOG2_E, 1e-6));
        assert_eq!((a[3][3], a[4][3], a[5][3]), (0.0, 5.0, 150.0));
        assert!(near(a[5][0], 4.001_68e-4 * 0.99, 1e-6));
        assert_eq!(a[6], [0.2; 4]);
    }

    /// Atmosphere not enabled, or the real sun kept: none.
    #[test]
    fn a_disabled_or_real_sun_setting_gives_none() {
        assert_eq!(
            constants(&Setting {
                flags: 2,
                ..haze_skydome()
            }),
            None
        );
        assert_eq!(
            constants(&Setting {
                flags: 1,
                ..haze_skydome()
            }),
            None
        );
    }

    /// Thin betas zero the sun; the thickness floor is 0.1.
    #[test]
    fn thin_betas_zero_the_sun_and_thickness_has_a_floor() {
        let a = constants(&Setting {
            beta_m: [0.0; 3],
            beta_p: [1e-5, 1.0, 1.0],
            max_fog_thickness: -3.0,
            ..haze_skydome()
        })
        .unwrap();
        assert_eq!(a[1], [0.0, 0.0, 0.0, 0.1]);
    }

    /// Bit 0 wins over bit 1; neither is the camera's.
    #[test]
    fn shader_flags_pick_the_setting() {
        assert_eq!(selection(3, 1), Selection::Off);
        assert_eq!(selection(2, 1), Selection::Custom(1));
        assert_eq!(selection(0, 4), Selection::Camera);
    }

    /// A camera selection is setting 0 while no BSP has a palette entry (a
    /// cluster at -1 takes the first setting); a palette makes it vary.
    #[test]
    fn the_camera_s_setting_is_the_first_while_no_cluster_names_one() {
        assert_eq!(camera_setting(&[]), Ok(0));
        assert_eq!(camera_setting(&[0, 0]), Ok(0));
        assert!(camera_setting(&[0, 2]).unwrap_err().contains("BSP 1"));
    }
}
