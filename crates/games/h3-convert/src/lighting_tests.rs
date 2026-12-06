//! The slice pair decode by hand; the disc tier converts Guardian's
//! lighting from `$H3_ISO` and skips without it.

use content::lightmap_bundle::{self as lm, Bundle, Owner, Texel, f16_unpack};

use super::*;

#[test]
fn a_slice_pair_decodes_to_its_scaled_sum() {
    // both slices full: 2 (1 + 1) - 2 = 2, alphas 1, scale 3
    assert_eq!(decode_pair([255; 4], [255; 4], 3.0), [6.0; 3]);
    // 0 + 1 is the zero point
    assert_eq!(
        decode_pair([0, 0, 0, 255], [255, 255, 255, 255], 5.0),
        [0.0; 3]
    );
    // both empty is -2 times the scale
    assert_eq!(decode_pair([0, 0, 0, 255], [0, 0, 0, 255], 0.5), [-1.0; 3]);
    // the alphas multiply into the scale: 1 * 51/255 = 0.2
    let d = decode_pair([255, 0, 255, 255], [255, 0, 0, 51], 10.0);
    let want = [2.0 * 2.0, -2.0 * 2.0, 0.0];
    for c in 0..3 {
        assert!((d[c] - want[c]).abs() < 1e-5, "{d:?}");
    }
}

/// Guardian's lighting, converted.
fn guardian_lighting() -> Option<Lighting> {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return None;
    };
    let mut set = h3_map::disc::open_set(
        || std::fs::File::open(&path).map(std::io::BufReader::new),
        "guardian",
    )
    .unwrap();
    Some(convert(&mut set, 0, "guardian").unwrap())
}

fn luminance(c: [f32; 3]) -> f32 {
    lm::irradiance::LUMINANCE
        .iter()
        .zip(c)
        .map(|(w, v)| w * v)
        .sum()
}

/// Guardian's lighting converts, every value is finite, and the bundle
/// writes and reads back unchanged.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_lighting_bundle_writes_and_reads_back() {
    let Some(l) = guardian_lighting() else { return };
    let b = &l.bundle;
    let pv: std::collections::BTreeMap<_, usize> =
        l.per_vertex.iter().fold(Default::default(), |mut m, p| {
            *m.entry(p.buffer.map(|(d, s, _)| (d, s))).or_default() += 1;
            m
        });
    eprintln!(
        "scales {:?}; {} pages {:?}; charts: {} clusters, {} instances; per vertex {} (declaration, stride: count {pv:?}); unlit {}",
        l.scales,
        b.sh_pages.len(),
        b.sh_pages
            .iter()
            .map(|p| (p.index, p.width, p.height))
            .collect::<Vec<_>>(),
        b.manifest
            .charts
            .iter()
            .filter(|c| c.owner == Owner::Cluster)
            .count(),
        b.manifest
            .charts
            .iter()
            .filter(|c| c.owner == Owner::Instance)
            .count(),
        l.per_vertex.len(),
        l.unlit_instances.len(),
    );
    assert!(l.scales.iter().take(5).all(|s| s.is_finite() && *s > 0.0));
    assert!(!b.sh_pages.is_empty());
    assert!(b.manifest.charts.iter().any(|c| c.owner == Owner::Cluster));
    for p in &b.sh_pages {
        assert_eq!(p.mips.len(), 1);
        let n = (p.width * p.height) as usize;
        let l0 = &p.mips[0];
        assert!(l0.sh.iter().all(|s| s.len() == n));
        // band 0's luminance and the dominant light over the texels used
        let (mut used, mut dc, mut dom, mut neg_dom) = (0usize, 0f64, 0f64, 0usize);
        for t in 0..n {
            let v: [[f32; 4]; 4] = std::array::from_fn(|k| l0.sh[k][t].map(f16_unpack));
            assert!(
                v.iter().flatten().all(|x| x.is_finite()),
                "texel {t}: {v:?}"
            );
            let d = [v[0][3], v[1][3], v[2][3]];
            if v.iter().flatten().any(|x| *x != 0.0) {
                used += 1;
                dc += f64::from(luminance([v[0][0], v[0][1], v[0][2]]));
                dom += f64::from(luminance(d));
                neg_dom += usize::from(d.iter().any(|x| *x < 0.0));
            }
        }
        eprintln!(
            "page {}: {used} of {n} texels hold light; mean L00 luminance {:.4}, mean dominant {:.4}, {neg_dom} with a negative dominant channel",
            p.index,
            dc / used.max(1) as f64,
            dom / used.max(1) as f64,
        );
        assert!(used > 0 && dc > 0.0, "page {}", p.index);
    }
    let dir = std::env::temp_dir().join(format!("h3-lighting-{}", std::process::id()));
    let path = lm::path_for(&dir, "guardian", 0, &b.manifest.state_hash);
    b.write(&path).unwrap();
    let back = Bundle::read(&path).unwrap();
    assert_eq!(back.manifest.basis, lm::Basis::Halo3);
    assert_eq!(back.manifest.charts, b.manifest.charts);
    assert_eq!(back.sh_pages, b.sh_pages);
    assert_eq!(back.streams, b.streams);
    eprintln!(
        "bundle: {} bytes",
        std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0)
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A section vertex's normal from its packed frame (11:11:10, x lowest).
fn unpack_normal(w: u32) -> [f32; 3] {
    let s = |v: u32, bits: u32, scale: f32| {
        let shift = 32 - bits;
        (((v << shift) as i32) >> shift) as f32 / scale
    };
    let n = [
        s(w & 0x7ff, 11, 1023.0),
        s((w >> 11) & 0x7ff, 11, 1023.0),
        s(w >> 22, 10, 511.0),
    ];
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    n.map(|v| v / l)
}

/// Up-facing vertices lit per pixel (they have lightmap coordinates) read
/// finite irradiance from their texel, and nearly all of it is light.
/// With `H3_SH_PNG` set, the page's irradiance on an up-facing normal is
/// written there as a false-colour PNG.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_up_facing_texels_have_finite_non_zero_irradiance() {
    let Some(l) = guardian_lighting() else { return };
    let Some(c) = crate::tests::guardian() else {
        return;
    };
    // Guardian keys every chart to one page; the sections do not say which
    // chart a vertex came from.
    assert_eq!(l.bundle.sh_pages.len(), 1, "Guardian has one lighting page");
    let page = &l.bundle.sh_pages[0];
    let (mut tried, mut lit) = (0, 0);
    for s in &c.sections[..c.source_clusters] {
        // Only the vertices of parts whose material reads the page: an
        // instance lit per vertex is baked into its cluster's section, and
        // its vertices' coordinates name texels of the stream atlas.
        let mut on_page = vec![false; s.vertices.len()];
        for p in &s.parts {
            if matches!(c.materials[p.material as usize].chart, crate::shader::Chart::Page(_)) {
                for &i in &s.indices[p.first as usize..(p.first + p.count) as usize] {
                    on_page[i as usize] = true;
                }
            }
        }
        for (v, _) in s.vertices.iter().zip(&on_page).filter(|(_, page)| **page) {
            let n = unpack_normal(v.frame[0]);
            if n[2] < 0.9 || v.lightmap == [0.0, 0.0] {
                continue;
            }
            let at = Texel {
                page: page.index,
                mip: 0,
                x: ((v.lightmap[0] * page.width as f32) as u32).min(page.width - 1),
                y: ((v.lightmap[1] * page.height as f32) as u32).min(page.height - 1),
            };
            let e = lm::irradiance(&l.bundle, at, n, &[]).unwrap();
            assert!(e.iter().all(|x| x.is_finite()), "{at:?} {e:?}");
            tried += 1;
            lit += usize::from(luminance(e) > 0.0);
        }
    }
    eprintln!("up-facing vertices: {lit} of {tried} lit");
    assert!(tried >= 100 && lit * 10 >= tried * 9, "{lit} of {tried}");

    if let Ok(out) = std::env::var("H3_SH_PNG") {
        let (w, h) = (page.width, page.height);
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            for x in 0..w {
                let e = lm::irradiance(
                    &l.bundle,
                    Texel {
                        page: page.index,
                        mip: 0,
                        x,
                        y,
                    },
                    [0.0, 0.0, 1.0],
                    &[],
                )
                .unwrap();
                rgb.extend(false_colour(luminance(e)));
            }
        }
        let f = std::fs::File::create(&out).unwrap();
        let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&rgb).unwrap();
        eprintln!("wrote {out}");
    }
}

/// Luminance on a log scale, 2^-4 to 2^6, as dark blue through green and
/// yellow to red; zero or less is black.
fn false_colour(lum: f32) -> [u8; 3] {
    if lum <= 0.0 || !lum.is_finite() {
        return [0; 3];
    }
    let t = ((lum.log2() + 4.0) / 10.0).clamp(0.0, 1.0);
    let ramp = [
        [0.0, 0.0, 0.4],
        [0.0, 0.6, 1.0],
        [0.1, 0.9, 0.2],
        [1.0, 0.9, 0.0],
        [1.0, 0.1, 0.0],
    ];
    let f = t * 4.0;
    let i = (f as usize).min(3);
    let k = f - i as f32;
    std::array::from_fn(|c| ((ramp[i][c] * (1.0 - k) + ramp[i + 1][c] * k) * 255.0).round() as u8)
}

/// A `cfxs` root of invented values: `flags`, then exposure 0.5, the
/// rate 0.02, the bounds 1 and 3, the target -4, the window 0.1 s; the
/// measure's blend 0.2 with no flags; the alt exposure's two settings
/// with no flags, stops 0.25 and blend 0.5.
fn cfxs(flags: u16) -> h3_map::Tag {
    cfxs_with(flags, 0, [0.25, 0.5])
}

/// The feedback law [`cfxs`] carries.
const LAW: lm::Feedback = lm::Feedback { rate: 0.02, window: 0.1, blend: 0.2 };

/// [`cfxs`] with the alt exposure's flags (both settings) and values;
/// the measure's blend passes on with the alt settings.
fn cfxs_with(flags: u16, alt_flags: u16, alt: [f32; 2]) -> h3_map::Tag {
    struct Mem(Vec<u8>);
    impl h3_map::tag::TagMemory for Mem {
        fn read_addr(&mut self, _addr: u32, len: usize) -> h3_map::Result<Vec<u8>> {
            Ok(self.0[..len].to_vec())
        }
    }
    let mut b = vec![0u8; 0xe4];
    b[0..2].copy_from_slice(&flags.to_be_bytes());
    b[0xc4..0xc6].copy_from_slice(&alt_flags.to_be_bytes());
    b[0xd4..0xd6].copy_from_slice(&alt_flags.to_be_bytes());
    b[0x20..0x22].copy_from_slice(&alt_flags.to_be_bytes());
    for (at, v) in [(0x4, 0.5f32), (0xc, LAW.rate), (0x10, 1.0), (0x14, 3.0), (0x18, -4.0), (0x1c, LAW.window), (0x24, LAW.blend), (0xc8, alt[0]), (0xd8, alt[1])] {
        b[at..at + 4].copy_from_slice(&v.to_be_bytes());
    }
    let def = h3_map::def::group(FourCc::new("cfxs").unwrap()).unwrap();
    h3_map::tag::read_root(&mut Mem(b), TagId(0), 0, def).unwrap()
}

/// The exposure fields read as default.xex applies them: bit 2 the
/// luminance feedback, bit 0 settings that pass on to the next tag (the
/// globals' camera effects), each setting on its own.
#[test]
fn a_camera_effects_tag_gives_its_exposure_or_passes_on() {
    let alt = Some(lm::AltExposure { stops: 0.25, blend: 0.5 });
    let want = Exposure { auto: false, exposure: 0.5, minimum: 1.0, maximum: 3.0, auto_target: -4.0, alt, feedback: Some(LAW) };
    assert_eq!(exposure(&cfxs(0x10).root, None).unwrap(), Some(want));
    assert_eq!(exposure(&cfxs(0x14).root, None).unwrap(), Some(Exposure { auto: true, ..want }));
    assert_eq!(exposure(&cfxs(0x15).root, None).unwrap(), None);
    let globals = cfxs_with(0x14, 0x11, [0.0, 0.3]);
    let from_globals = Some(lm::AltExposure { stops: 0.0, blend: 0.3 });
    assert_eq!(
        exposure(&cfxs(0x15).root, Some(&globals.root)).unwrap(),
        Some(Exposure { auto: true, ..want }),
        "the exposure passes on; the alt settings are its own"
    );
    let passes = cfxs_with(0x10, 0x11, [9.0, 9.0]);
    assert_eq!(exposure(&passes.root, Some(&globals.root)).unwrap(), Some(Exposure { alt: from_globals, ..want }));
    assert_eq!(
        exposure(&passes.root, None).unwrap(),
        Some(Exposure { alt: None, feedback: None, ..want }),
        "the measure's blend passes on with nothing to take it from: no law"
    );
}

/// Guardian's scenario names its own camera effects, with the luminance
/// feedback on and the exposure held between 1.25 and 2.5 stops; its alt
/// exposure settings pass on (flags 0x11) to `globals\default`'s.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_lighting_carries_the_camera_exposure() {
    let Some(l) = guardian_lighting() else { return };
    let e = l.bundle.manifest.exposure.expect("guardian's camera_effects");
    eprintln!("guardian exposure: {e:?}");
    assert_eq!(
        e,
        Exposure {
            auto: true,
            exposure: 0.0,
            minimum: 1.25,
            maximum: 2.5,
            auto_target: f32::from_bits(0xc08f_2a72),
            alt: Some(lm::AltExposure { stops: 0.0, blend: f32::from_bits(0x3e99_999a) }),
            // cfxs + 0xc, 0x1c and 0x24: 0.02, 1/30 s and 0.2.
            feedback: Some(lm::Feedback {
                rate: f32::from_bits(0x3ca3_d70a),
                window: f32::from_bits(0x3d08_8889),
                blend: f32::from_bits(0x3e4c_cccd),
            }),
        }
    );
    // rasterizer_globals' auto_exposure_weight: 18 by 10 bytes.
    let w = l.bundle.manifest.exposure_weights.expect("the measure's weight map");
    eprintln!("guardian exposure weights {}x{}: {:?}", w.width, w.height, w.texels);
    assert_eq!((w.width, w.height, w.texels.len()), (18, 10, 180));
    assert!(w.texels.iter().any(|&t| t > 0), "some of the frame is weighed");
}

/// One invented vertex of a per-vertex SH stream: five big-endian
/// `BYTE4N` words of exponent, blue, green, red.
const VERTEX: [u8; PER_VERTEX_STRIDE] = [
    0xf8, 0x20, 0x40, 0x7f, // dominant: 2^(31.75 * -8 / 127) = 2^-2
    0x00, 0x30, 0x50, 0x60, // L00: 2^0
    0xfc, 0xf0, 0x10, 0x08, // L1-1: 2^-1
    0x04, 0x02, 0x04, 0x06, // L10: 2^1
    0xfc, 0x80, 0xe0, 0x00, // L11: 2^-1; blue -128 clamps to -1
];

/// `static_per_vertex`'s decode by hand: each word's red, green, blue
/// over 127 times `2^(31.75 * exponent / 127)`; the dominant light in
/// `w` of coefficients 0 to 2.
#[test]
fn a_per_vertex_element_decodes_as_static_per_vertex_does() {
    let q = |v: f32| v / 127.0;
    let want = [
        [q(96.0), q(80.0), q(48.0), 0.25],
        [0.5 * q(8.0), 0.5 * q(16.0), 0.5 * q(-16.0), 0.25 * q(64.0)],
        [2.0 * q(6.0), 2.0 * q(4.0), 2.0 * q(2.0), 0.25 * q(32.0)],
        [0.0, 0.5 * q(-32.0), -0.5, 0.0],
    ];
    let got = decode_vertex(&VERTEX);
    for k in 0..4 {
        for c in 0..4 {
            assert!((got[k][c] - want[k][c]).abs() < 1e-6, "sh{k}[{c}]: {} want {}", got[k][c], want[k][c]);
        }
    }
    // The largest exponent, 127: 2^31.75.
    assert_eq!(decode_word([0x7f, 0, 0, 0x7f]), [31.75f32.exp2(), 0.0, 0.0]);
    // Two vertices make two texels of the stream, each through f16.
    let level = decode_vertices(&[VERTEX, VERTEX].concat());
    assert_eq!(level.sh[0].len(), 2);
    assert_eq!(level.sh[0][1], decode_vertex(&VERTEX)[0].map(f16_pack));
}

/// Guardian's instances lit per vertex: 426 streams, one texel for each
/// vertex of the instance's mesh, every texel finite, L00 never negative
/// and every value inside what the exponent byte can reach.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_per_vertex_sh_decodes() {
    let Some(l) = guardian_lighting() else { return };
    let b = &l.bundle;
    assert_eq!(l.per_vertex.len(), 426, "Guardian's instances lit per vertex");
    assert_eq!(b.streams.len(), l.per_vertex.len());
    let want = Some((geometry::DECL_PER_VERTEX_SH, PER_VERTEX_STRIDE as u16));
    assert!(l.per_vertex.iter().all(|p| p.buffer.map(|(d, s, _)| (d, s)) == want));
    let charts = b.manifest.charts.iter().filter(|c| c.stream.is_some()).count();
    assert_eq!(charts, 426, "a chart for each stream");
    let (mut vertices, mut lo, mut hi) = (0usize, [[f32::MAX; 4]; 4], [[f32::MIN; 4]; 4]);
    for (s, p) in b.streams.iter().zip(&l.per_vertex) {
        let lm::StreamData::Halo3(level) = &s.data else { panic!("stream {} is not Halo 3's", s.index) };
        assert_eq!(level.sh[0].len() as u32, p.buffer.unwrap().2, "stream {}", s.index);
        vertices += level.sh[0].len();
        for i in 0..level.sh[0].len() {
            for k in 0..4 {
                let t = level.sh[k][i].map(f16_unpack);
                for c in 0..4 {
                    assert!(t[c].is_finite(), "stream {} vertex {i}: {t:?}", s.index);
                    lo[k][c] = lo[k][c].min(t[c]);
                    hi[k][c] = hi[k][c].max(t[c]);
                }
            }
        }
    }
    eprintln!("{} streams, {vertices} vertices; per layer min {lo:?} max {hi:?}", b.streams.len());
    assert_eq!(vertices, 111_447, "Guardian's per-vertex elements");
    assert!(lo[0][..3].iter().all(|&v| v >= 0.0), "L00 is never negative: {:?}", lo[0]);
    assert!(hi.iter().flatten().chain(lo.iter().flatten()).all(|v| v.abs() <= 31.75f32.exp2()));
    // The exponent byte reaches 31 (2^7.75) on Guardian: its brightest
    // dominant light is about 200, its brightest L00 about 70.
    assert!(hi[0][3] > 100.0 && hi[0][3] < 256.0, "dominant red max {}", hi[0][3]);
    assert!(hi[0][0] > 10.0 && hi[0][0] < 256.0, "L00 red max {}", hi[0][0]);
}

/// The sun of a sky's lights is its last, normalised, its colour the
/// intensity times the solid angle; an empty list or a zero direction
/// names none.
#[test]
fn a_skys_sun_is_its_last_light() {
    let dome = SkyLight { direction: [0.0, 0.0, 1.0], intensity: [0.1; 3], solid_angle: 0.063 };
    let sun = SkyLight { direction: [1.282, 0.598, 1.414], intensity: [100.0, 50.0, 25.0], solid_angle: 0.5 };
    let (d, c) = sun_of(&[dome, dome, sun]).unwrap();
    let want = [0.641f32, 0.299, 0.707];
    let len = want.iter().map(|v| v * v).sum::<f32>().sqrt();
    for k in 0..3 {
        assert!((d[k] - want[k] / len).abs() < 1e-5, "{d:?}");
    }
    assert_eq!(c, [50.0, 25.0, 12.5]);
    assert!(sun_of(&[]).is_err());
    assert!(sun_of(&[sun, SkyLight { direction: [0.0; 3], ..sun }]).is_err());
}

/// A BSP's sky is its default when it names one, else the one sky active
/// on it; none or several active (with no default) is no sky.
#[test]
fn a_bsps_sky_is_its_default_or_its_one_active_sky() {
    assert_eq!(sky_of(-1, &[0b1], 0), Ok(0));
    assert_eq!(sky_of(-1, &[0b10, 0b01], 0), Ok(1));
    assert_eq!(sky_of(1, &[0b1, 0b1], 0), Ok(1));
    assert!(sky_of(2, &[0b1, 0b1], 0).is_err());
    assert!(sky_of(-1, &[0b1, 0b1], 0).is_err());
    assert!(sky_of(-1, &[0b10], 0).is_err());
    assert!(sky_of(-1, &[], 0).is_err());
    assert!(sky_of(-1, &[-1], 70).is_err());
}

/// The bundle stores the sun the level's sky names
/// (docs/games/h3/dynamic-lighting.md, "The sun"): the last `sky_lights`
/// element of the sky object's render model, sky 0 on both maps.
/// Valhalla's equals the sun its atmosphere overrides with (`haze_skydome`:
/// pitch 45, heading 25, about (0.641, 0.299, 0.707); `atmosphere::sun`);
/// Guardian's is about (0.355, 0.727, 0.588)
/// (docs/games/h3/notes/2026-12-06-sky-evidence.md). The fit of the
/// bundle's brightest dominant lights (`native_render::h3::lights::fit_sun`,
/// a check only) agrees with it: the lightmaps were baked with that sun.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_levels_bundles_store_the_sun_their_sky_names() {
    let Some(path) = crate::tests::iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let cos = |a: [f32; 3], b: [f32; 3]| -> f32 { a.iter().zip(b).map(|(x, y)| x * y).sum() };
    for (map, sky) in [("guardian", [0.355f32, 0.727, 0.588]), ("riverworld", [0.641, 0.299, 0.707])] {
        let mut set = h3_map::disc::open_set(|| std::fs::File::open(&path).map(std::io::BufReader::new), map).unwrap();
        let l = convert(&mut set, 0, map).unwrap();
        let stored = l.bundle.manifest.sky_sun.unwrap_or_else(|| panic!("{map}: no sky sun: {:?}", l.no_sky_sun));
        let fit = native_render::h3::lights::fit_sun(&l.bundle);
        eprintln!("{map}: stored {stored:?}; fitted {fit:?}");
        assert_eq!(stored.sky, 0, "{map}");
        assert!(cos(stored.direction, sky) > 0.9999, "{map}: stored {:?}, sky {sky:?}", stored.direction);
        assert!(stored.colour.iter().all(|&c| c > 0.0), "{map}: {:?}", stored.colour);
        assert_eq!(native_render::h3::lights::sky_sun(&l.bundle), Some(stored.direction), "{map}: the renderer's sun");
        if map == "riverworld" {
            let scnr_id = set.main.singleton(h3_map::FourCc::new("scnr").unwrap()).unwrap();
            let scnr = set.main.read_typed(scnr_id).unwrap();
            let skya = set.main.read_typed(scnr.root.tag_ref("sky_parameters").unwrap().datum).unwrap();
            let settings = skya.root.block("atmosphere_settings").unwrap();
            let (_, atmosphere) = crate::atmosphere::sun(&crate::atmosphere::Setting::read(&settings[1]));
            eprintln!("riverworld: haze_skydome's sun {atmosphere:?}");
            assert!(cos(stored.direction, atmosphere) > 0.9999, "riverworld: the sky light {:?}, the atmosphere {atmosphere:?}", stored.direction);
        }
        let fit = fit.unwrap_or_else(|| panic!("{map}'s bundle fits no sun"));
        eprintln!("{map}: cosine of the fit to the sky's sun {}", cos(fit, stored.direction));
        // Guardian's bake is lit mostly from inside the forest: its
        // brightest lights are not the sky's sun (cosine 0.34), so only
        // Valhalla's open bake must agree with it.
        if map == "riverworld" {
            assert!(cos(fit, stored.direction) > 0.9, "{map}: the bake's brightest lights {fit:?} are not the sky's sun");
        }
    }
}
