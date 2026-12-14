//! A Halo 3 material's atmosphere as Halo 3's vertex stage takes it
//! (docs/games/h3/objects.md, "The sky's atmosphere").
//!
//! Halo 3 fogs a surface in its vertex shader from seven constants
//! (`c233`..`c238`, `c15`) built from one `skya` atmosphere setting. The
//! stored shader carries them ([`h3_tags::shader::Halo3Shader::atmosphere`])
//! and the sky's parts draw under them; Halo 2's fog stays the level's.
//!
//! | Retail (XEX) | Here |
//! |---|---|
//! | `0x82171968`: `shader_flags` bit 0 off, bit 1 the setting `custom_fog_setting_index` names, else the camera cluster's | [`selection`] |
//! | `0x82165860`: the camera cluster's setting, the first when the cluster names -1 | [`camera_table`], [`cluster_slot`] |
//! | `0x8216c7d8`: the overridden sun's colour and direction | [`sun`] |
//! | `0x8216ca48`: the constants | [`constants`] |

use std::io::{Read, Seek};

use h3_map::tag::Struct;
use h3_map::{FourCc, H3Map, TagId};
use h3_tags::shader::{ATMOSPHERE_OFF, Atmosphere, CAMERA_SLOTS};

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

/// One structure BSP's `atmosphere_palette` (`sbsp +0x84`): each entry's
/// `atmosphere_setting_index` into the sky's settings (-1 for none).
pub type Palette = Vec<i16>;

/// The setting a cluster naming no palette entry takes (`0x82165860`: the
/// sky atmosphere's first).
pub const DEFAULT_SETTING: i64 = 0;

/// The settings a camera selection chooses between, by slot
/// ([`h3_tags::shader::Halo3Shader::camera_atmospheres`]): slot 0 is
/// [`DEFAULT_SETTING`], then each setting the palettes name, in order of
/// first appearance. A setting past [`CAMERA_SLOTS`] is a loss, named in
/// the second part: its clusters take slot 0.
///
/// Guardian's and Valhalla's palettes are empty, so their table is the one
/// setting and a camera selection is that setting wherever the camera
/// stands.
pub fn camera_table(palettes: &[Palette]) -> (Vec<i64>, Option<String>) {
    let mut table = vec![DEFAULT_SETTING];
    let mut lost = None;
    for &setting in palettes.iter().flatten() {
        let setting = i64::from(setting);
        if setting < 0 || table.contains(&setting) {
            continue;
        }
        if table.len() == CAMERA_SLOTS {
            lost.get_or_insert_with(|| {
                format!("the palettes name more than {CAMERA_SLOTS} settings: the clusters of the rest take setting {DEFAULT_SETTING}")
            });
            continue;
        }
        table.push(setting);
    }
    (table, lost)
}

/// The slot of the table `table` a cluster takes, from its
/// `atmosphere_index` into its BSP's `palette`: -1, an index past the
/// palette, a palette entry naming no setting and a setting past the table
/// take slot 0 (`0x82165860`). The byte the cluster stores in `+0x6f`.
pub fn cluster_slot(table: &[i64], palette: &[i16], atmosphere_index: i64) -> u8 {
    usize::try_from(atmosphere_index)
        .ok()
        .and_then(|e| palette.get(e))
        .and_then(|&s| table.iter().position(|&t| t == i64::from(s)))
        .map_or(0, |slot| slot as u8)
}

/// `sbsp +0x84`: the `atmosphere_palette` block (count, then address), its
/// elements `PALETTE_ENTRY` bytes with the setting index (`i16`) at `+4`.
const ATMOSPHERE_PALETTE: usize = 0x84;
const PALETTE_ENTRY: usize = 8;

/// The `atmosphere_palette` of the structure BSP tag `id`.
pub fn palette_of<R: Read + Seek>(m: &mut H3Map<R>, id: TagId) -> Result<Palette> {
    let at = m.tag(id)?.vaddr;
    let b = m.read_tag_addr(at, ATMOSPHERE_PALETTE + 8)?;
    let word = |o: usize| u32::from_be_bytes(b[o..o + 4].try_into().expect("four bytes"));
    let n = word(ATMOSPHERE_PALETTE) as usize;
    if n == 0 {
        return Ok(Vec::new());
    }
    if n > 256 {
        return Err(invalid(format!("an atmosphere palette of {n} entries")));
    }
    let e = m.read_tag_addr(word(ATMOSPHERE_PALETTE + 4), n * PALETTE_ENTRY)?;
    Ok(e.chunks_exact(PALETTE_ENTRY).map(|e| i16::from_be_bytes([e[4], e[5]])).collect())
}

/// Each structure BSP's `atmosphere_palette`, in the map's order.
pub fn palettes<R: Read + Seek>(m: &mut H3Map<R>) -> Result<Vec<Palette>> {
    let sbsp = FourCc::new("sbsp").ok_or_else(|| invalid("fourcc"))?;
    m.tags_of_group(sbsp).into_iter().map(|id| palette_of(m, id)).collect()
}

/// What a render method draws under: [`of`]'s answer and the camera table.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    /// The one atmosphere ([`h3_tags::shader::Halo3Shader::atmosphere`]):
    /// the camera table's slot 0 for a camera selection with a table.
    pub atmosphere: Option<Atmosphere>,
    /// The camera selection's slots
    /// ([`h3_tags::shader::Halo3Shader::camera_atmospheres`]), including
    /// a single default slot. Custom settings and opt-outs have no table.
    pub camera: Vec<Atmosphere>,
    /// Why part of it is not read (a loss), when part is not.
    pub lost: Option<String>,
}

/// The atmosphere of setting `i` of `settings`, or `None` and why not
/// (named when it is a loss rather than Halo 3's own "none").
fn of_setting(settings: &[Setting], i: i64) -> (Option<Atmosphere>, Option<String>) {
    // An index out of range draws none, as Halo 3's.
    let Some(s) = usize::try_from(i).ok().and_then(|i| settings.get(i)) else {
        return (None, None);
    };
    if s.flags & 1 != 0 && s.flags & 2 == 0 {
        return (
            None,
            Some(format!("its atmosphere setting {i}: the real sun (not overridden) is not read")),
        );
    }
    (constants(s), None)
}

/// The atmosphere render method `id` draws under, or `None` and why not
/// (named when it is a loss rather than Halo 3's own "none"). A camera
/// selection draws the cluster's setting ([`camera_table`]): setting 0 on
/// the maps whose palettes name nothing else (Guardian's sky,
/// `forest_base`), else slot 0's here and every slot in [`drawn`].
pub fn of<R: Read + Seek>(
    m: &mut H3Map<R>,
    id: TagId,
) -> Result<(Option<Atmosphere>, Option<String>)> {
    let d = drawn(m, id)?;
    Ok((d.atmosphere, d.lost))
}

/// What render method `id` draws under, with the camera table.
pub fn drawn<R: Read + Seek>(m: &mut H3Map<R>, id: TagId) -> Result<Drawn> {
    let tag = m.read_typed(id)?;
    let flags = tag.root.int("shader_flags").unwrap_or(0);
    let index = tag.root.int("custom_fog_setting_index").unwrap_or(-1);
    let selected = selection(flags, index);
    let (slots, table_lost) = match selected {
        Selection::Off => return Ok(Drawn::default()),
        Selection::Custom(i) => (vec![i], None),
        Selection::Camera => camera_table(&palettes(m)?),
    };
    let skya = FourCc::new("skya").ok_or_else(|| invalid("fourcc"))?;
    let all = m.tags_of_group(skya);
    let [sky] = all.as_slice() else {
        return Ok(Drawn {
            lost: Some(format!(
                "its atmosphere setting {}: the map has {} sky_atmosphere tags, not one",
                slots[0],
                all.len()
            )),
            ..Drawn::default()
        });
    };
    let t = m.read_typed(*sky)?;
    let settings: Vec<Setting> = t.root.block("atmosphere_settings").unwrap_or(&[]).iter().map(Setting::read).collect();
    let each: Vec<_> = slots.iter().map(|&i| of_setting(&settings, i)).collect();
    let lost = table_lost.or_else(|| each.iter().find_map(|(_, why)| why.clone()));
    // A one-slot camera selection must stay distinct from a fixed sky or
    // effect setting when another material family draws on this level.
    let camera = if selected == Selection::Camera {
        each.iter().map(|(a, _)| a.unwrap_or(ATMOSPHERE_OFF)).collect()
    } else {
        Vec::new()
    };
    Ok(Drawn { atmosphere: each[0].0, camera, lost })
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

    /// A camera selection is the one setting 0 while no palette names
    /// another; a palette entry adds a slot, and a cluster takes its entry's
    /// slot, or slot 0 when it names none.
    #[test]
    fn the_camera_s_setting_is_the_first_unless_a_palette_names_another() {
        assert_eq!(camera_table(&[]), (vec![0], None));
        assert_eq!(camera_table(&[vec![], vec![0, 0]]), (vec![0], None));
        let (table, lost) = camera_table(&[vec![2], vec![2, 5, -1]]);
        assert_eq!((table.as_slice(), lost), (&[0, 2, 5][..], None));
        let palette = [2i16, 5, -1, 9];
        assert_eq!(cluster_slot(&table, &palette, -1), 0, "a cluster naming none");
        assert_eq!(cluster_slot(&table, &palette, 0), 1);
        assert_eq!(cluster_slot(&table, &palette, 1), 2);
        assert_eq!(cluster_slot(&table, &palette, 2), 0, "an entry naming no setting");
        assert_eq!(cluster_slot(&table, &palette, 3), 0, "a setting past the table");
        assert_eq!(cluster_slot(&table, &palette, 7), 0, "an index past the palette");
        assert_eq!(cluster_slot(&[0], &[], -1), 0);
    }

    /// More settings than slots is a named loss; the extra clusters take
    /// slot 0.
    #[test]
    fn a_palette_past_the_slots_is_a_named_loss() {
        let (table, lost) = camera_table(&[vec![1, 2, 3, 4, 5]]);
        assert_eq!(table, vec![0, 1, 2, 3]);
        assert!(lost.unwrap().contains("more than 4"));
        assert_eq!(cluster_slot(&table, &[1, 2, 3, 4, 5], 4), 0);
    }

    /// A setting that is off or out of range draws none; the real sun kept
    /// is a named loss.
    #[test]
    fn a_setting_is_none_or_a_loss_by_its_flags() {
        let settings = [haze_skydome(), Setting { flags: 1, ..haze_skydome() }, Setting { flags: 0, ..haze_skydome() }];
        assert!(of_setting(&settings, 0).0.is_some());
        let (a, why) = of_setting(&settings, 1);
        assert!(a.is_none() && why.unwrap().contains("real sun"));
        assert_eq!(of_setting(&settings, 2), (None, None));
        assert_eq!(of_setting(&settings, 9), (None, None));
        assert_eq!(of_setting(&settings, -1), (None, None));
    }
}
