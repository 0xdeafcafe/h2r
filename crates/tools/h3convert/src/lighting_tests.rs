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
    let mut set = h3map::disc::open_set(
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
        for v in &s.vertices {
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
/// bounds 1 and 3, the target -4.
fn cfxs(flags: u16) -> h3map::Tag {
    struct Mem(Vec<u8>);
    impl h3map::tag::TagMemory for Mem {
        fn read_addr(&mut self, _addr: u32, len: usize) -> h3map::Result<Vec<u8>> {
            Ok(self.0[..len].to_vec())
        }
    }
    let mut b = vec![0u8; 0xe4];
    b[0..2].copy_from_slice(&flags.to_be_bytes());
    for (at, v) in [(0x4, 0.5f32), (0x10, 1.0), (0x14, 3.0), (0x18, -4.0)] {
        b[at..at + 4].copy_from_slice(&v.to_be_bytes());
    }
    let def = h3map::def::group(FourCc::new("cfxs").unwrap()).unwrap();
    h3map::tag::read_root(&mut Mem(b), TagId(0), 0, def).unwrap()
}

/// The exposure fields read as default.xex applies them: bit 2 the
/// luminance feedback, bit 0 settings that pass on to the next tag.
#[test]
fn a_camera_effects_tag_gives_its_exposure_or_passes_on() {
    let want = Exposure { auto: false, exposure: 0.5, minimum: 1.0, maximum: 3.0, auto_target: -4.0 };
    assert_eq!(exposure(&cfxs(0x10).root).unwrap(), Some(want));
    assert_eq!(exposure(&cfxs(0x14).root).unwrap(), Some(Exposure { auto: true, ..want }));
    assert_eq!(exposure(&cfxs(0x15).root).unwrap(), None);
}

/// Guardian's scenario names its own camera effects, with the luminance
/// feedback on and the exposure held between 1.25 and 2.5 stops.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_lighting_carries_the_camera_exposure() {
    let Some(l) = guardian_lighting() else { return };
    let e = l.bundle.manifest.exposure.expect("guardian's camera_effects");
    eprintln!("guardian exposure: {e:?}");
    assert_eq!(
        e,
        Exposure { auto: true, exposure: 0.0, minimum: 1.25, maximum: 2.5, auto_target: f32::from_bits(0xc08f_2a72) }
    );
}
