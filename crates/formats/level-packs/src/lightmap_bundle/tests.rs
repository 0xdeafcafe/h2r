use super::*;
use crate::testutil::Rng;

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("h2lm-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn rgb9e5_round_trips_within_precision() {
    assert_eq!(rgb9e5_unpack(rgb9e5_pack([0.0; 3])), [0.0; 3]);
    let mut rng = Rng::new(7);
    for _ in 0..2000 {
        let scale = 2f32.powi(rng.below(30) as i32 - 14);
        let v = [0, 1, 2].map(|_| (rng.next() >> 40) as f32 / (1u64 << 24) as f32 * scale);
        let max = v[0].max(v[1]).max(v[2]);
        let back = rgb9e5_unpack(rgb9e5_pack(v));
        for i in 0..3 {
            // half a step of the shared exponent: 2^-9 of the largest
            let tol = max * 2f32.powi(-8) + 2f32.powi(-25);
            assert!((back[i] - v[i]).abs() <= tol, "{v:?} {back:?}");
        }
    }
}

#[test]
fn rgb9e5_edges() {
    // below the smallest step goes to 0; the step itself holds
    assert_eq!(rgb9e5_unpack(rgb9e5_pack([1e-9; 3])), [0.0; 3]);
    let step = 2f32.powi(-24);
    assert_eq!(
        rgb9e5_unpack(rgb9e5_pack([step, 0.0, 0.0])),
        [step, 0.0, 0.0]
    );
    // powers of two are exact across the range
    for e in -14..=15 {
        let v = 2f32.powi(e);
        assert_eq!(rgb9e5_unpack(rgb9e5_pack([v, v, v])), [v; 3], "2^{e}");
    }
    // large values clamp, as do infinity, negatives and NaN
    assert_eq!(
        rgb9e5_unpack(rgb9e5_pack([1e9, f32::INFINITY, 65408.0])),
        [RGB9E5_MAX; 3]
    );
    assert_eq!(
        rgb9e5_unpack(rgb9e5_pack([-1.0, f32::NAN, 1.0])),
        [0.0, 0.0, 1.0]
    );
    // a mantissa that rounds up carries into the exponent
    let near = 2.0 - 2f32.powi(-12);
    assert_eq!(rgb9e5_unpack(rgb9e5_pack([near, 0.0, 0.0]))[0], 2.0);
}

#[test]
fn snorm8_round_trips() {
    for b in -127..=127i8 {
        assert_eq!(snorm8_pack(snorm8_unpack(b)), b);
    }
    assert_eq!(snorm8_unpack(-128), -1.0);
    assert_eq!(snorm8_pack(2.0), 127);
    assert_eq!(snorm8_pack(-2.0), -127);
    assert_eq!(snorm8_pack(f32::NAN), 0);
    assert_eq!(snorm8_pack(0.0), 0);
    let mut rng = Rng::new(3);
    for _ in 0..1000 {
        let v = (rng.below(2001) as f32 - 1000.0) / 1000.0;
        assert!((snorm8_unpack(snorm8_pack(v)) - v).abs() <= 0.5 / 127.0 + 1e-6);
    }
}

#[test]
fn f16_round_trips_every_finite_half() {
    for h in 0..=u16::MAX {
        let v = f16_unpack(h);
        if v.is_finite() {
            // -0 packs to -0, so every finite pattern comes back
            assert_eq!(f16_pack(v), h, "{h:#06x} = {v}");
        }
    }
}

#[test]
fn f16_edges() {
    assert_eq!(f16_pack(0.0), 0);
    assert_eq!(f16_pack(1.0), 0x3c00);
    assert_eq!(f16_pack(-2.0), 0xc000);
    assert_eq!(f16_pack(65504.0), 0x7bff);
    assert_eq!(f16_pack(1e9), 0x7bff);
    assert_eq!(f16_pack(f32::NEG_INFINITY), 0xfbff);
    assert_eq!(f16_pack(f32::NAN), 0);
    // the smallest subnormal, and half of it rounds to even (zero)
    assert_eq!(f16_pack(2f32.powi(-24)), 1);
    assert_eq!(f16_pack(2f32.powi(-25)), 0);
    // the largest subnormal rounding up reaches the smallest normal
    assert_eq!(f16_pack(2f32.powi(-14) - 2f32.powi(-26)), 0x0400);
    // ties go to even: 1 + 2^-11 lies between 0x3c00 and 0x3c01
    assert_eq!(f16_pack(1.0 + 2f32.powi(-11)), 0x3c00);
    assert_eq!(f16_pack(1.0 + 3.0 * 2f32.powi(-11)), 0x3c02);
    // a mantissa carry steps the exponent
    assert_eq!(f16_pack(2.0 - 2f32.powi(-12)), 0x4000);
    assert_eq!(f16_unpack(0x7c00), f32::INFINITY);
    assert!(f16_unpack(0x7e00).is_nan());
    let mut rng = Rng::new(5);
    for _ in 0..2000 {
        let v = ((rng.next() >> 40) as f32 / (1u64 << 24) as f32 - 0.5)
            * 2f32.powi(rng.below(28) as i32 - 12);
        let back = f16_unpack(f16_pack(v));
        // half a step: 2^-11 relative, or half the subnormal step
        assert!(
            (back - v).abs() <= v.abs() * 2f32.powi(-11) + 2f32.powi(-25),
            "{v} {back}"
        );
    }
}

fn halo2_sample() -> Bundle {
    let mut rng = Rng::new(11);
    let suns = vec![
        Sun {
            sky: 0,
            light: 0,
            direction: [0.0, 0.6, 0.8],
            colour: [0.0; 3],
        },
        Sun {
            sky: 0,
            light: 1,
            direction: [1.0, 0.0, 0.0],
            colour: [0.0; 3],
        },
    ];
    let manifest = Manifest::new(
        "bloodgulch",
        0xdead_beef,
        0x1234_5678,
        1,
        Sha256::of(b"state"),
        "high",
        2,
        suns,
    );
    let mut pages = Vec::new();
    for (index, w, h) in [(0u32, 4u32, 2u32), (3, 3, 3)] {
        let mut mips = Vec::new();
        for m in 0..2 {
            let n = (mip_dim(w, m) * mip_dim(h, m)) as usize;
            mips.push(halo2_level(&mut rng, n, 2));
        }
        // Page 0 has shade layers over its 3 by 2 crop at density 2, with
        // two mips; page 3 has none.
        let mut shade = None;
        if index == 0 {
            let mut shade_mips: Vec<Vec<Vec<[u8; 2]>>> = Vec::new();
            for n in [24usize, 6] {
                let mut level = Vec::new();
                for _ in 0..2 {
                    let layer: Vec<[u8; 2]> = (0..n).map(|_| [rng.next() as u8, rng.next() as u8]).collect();
                    level.push(layer);
                }
                shade_mips.push(level);
            }
            shade = Some(Shade {
                crop: [1, 0, 3, 2],
                width: 6,
                height: 4,
                mips: shade_mips,
            });
        }
        pages.push(Page {
            index,
            width: w,
            height: h,
            mips,
            shade,
        });
    }
    Bundle::halo2(manifest, pages)
}

fn halo2_level(rng: &mut Rng, n: usize, suns: usize) -> Level {
    let tex = |rng: &mut Rng| -> Vec<[i8; 4]> {
        (0..n)
            .map(|_| [0, 1, 2, 3].map(|_| rng.next() as i8))
            .collect()
    };
    Level {
        ambient: (0..n)
            .map(|_| rgb9e5_pack([rng.below(100) as f32 / 7.0; 3]))
            .collect(),
        sh: [tex(rng), tex(rng), tex(rng)],
        suns: (0..suns).map(|_| tex(rng)).collect(),
    }
}

fn halo3_level(rng: &mut Rng, n: usize) -> ShLevel {
    ShLevel {
        sh: std::array::from_fn(|_| {
            (0..n)
                .map(|_| [0, 1, 2, 3].map(|_| f16_pack((rng.below(4001) as f32 - 2000.0) / 37.0)))
                .collect()
        }),
    }
}

fn halo3_sample() -> Bundle {
    let mut rng = Rng::new(13);
    let mut manifest = Manifest::new(
        "guardian",
        0x0bad_f00d,
        0x120c_1512,
        0,
        Sha256::of(b"import"),
        "import",
        1,
        Vec::new(),
    );
    manifest.basis = Basis::Halo3;
    manifest.charts = vec![
        Chart {
            owner: Owner::Cluster,
            index: 0,
            page: Some(0),
            stream: None,
        },
        Chart {
            owner: Owner::Instance,
            index: 7,
            page: None,
            stream: Some(2),
        },
    ];
    let sh_pages = vec![ShPage {
        index: 0,
        width: 8,
        height: 4,
        mips: vec![halo3_level(&mut rng, 32)],
    }];
    let streams = vec![Stream {
        index: 2,
        data: StreamData::Halo3(halo3_level(&mut rng, 5)),
    }];
    Bundle {
        manifest,
        pages: Vec::new(),
        sh_pages,
        streams,
    }
}

#[test]
fn bundle_round_trips_through_a_file() {
    let dir = tmp("round");
    let b = halo2_sample();
    let path = path_for(&dir, "blood gulch", 1, &b.manifest.state_hash);
    assert!(path.ends_with(format!(
        "lightmaps/blood_gulch-bsp1/{}.h2lm",
        b.manifest.state_hash
    )));
    b.write(&path).unwrap();
    let back = Bundle::read(&path).unwrap();
    assert_eq!(back.pages, b.pages);
    assert_eq!(back.manifest.basis, Basis::Halo2);
    assert_eq!(back.manifest.suns, b.manifest.suns);
    assert_eq!(back.manifest.state_hash, b.manifest.state_hash);
    // Two pages of two mips of six layers, and page 0's two mips of two
    // shade layers.
    assert_eq!(back.manifest.layers.len(), 2 * 2 * (4 + 2) + 2 * 2);
    assert_eq!(back.manifest.pages.len(), 2);
    assert_eq!(back.pages, b.pages);
    assert_eq!(
        back.manifest.pages[0].shade,
        Some(ShadeShape {
            crop: [1, 0, 3, 2],
            width: 6,
            height: 4,
            mips: 2
        })
    );
    assert_eq!(back.manifest.pages[1].shade, None);
    assert!(back.sh_pages.is_empty() && back.streams.is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

/// The transfer survives the manifest's text, and a bundle written
/// without one reads back without one (the game refuses it).
#[test]
fn the_transfer_round_trips_and_its_absence_reads_as_none() {
    let mut b = halo2_sample();
    let none = Bundle::from_bytes(&b.to_bytes().unwrap()).unwrap();
    assert_eq!(none.manifest.transfer, None);
    for t in [Transfer::Linear, Transfer::Gamma22] {
        b.manifest.transfer = Some(t);
        let back = Bundle::from_bytes(&b.to_bytes().unwrap()).unwrap();
        assert_eq!(back.manifest.transfer, Some(t));
    }
    assert_eq!(Transfer::Linear.encode([0.25, 2.0, 0.0]), [0.25, 2.0, 0.0]);
    let g = Transfer::Gamma22.encode([0.25, 1.0, -1.0]);
    assert!((g[0] - 0.25f32.powf(1.0 / 2.2)).abs() < 1e-6 && g[1] == 1.0 && g[2] == 0.0, "{g:?}");
}

#[test]
fn halo2_layer_names_are_unchanged() {
    let b = Bundle::from_bytes(&halo2_sample().to_bytes().unwrap()).unwrap();
    let names: Vec<&str> = b.manifest.layers[..6]
        .iter()
        .map(|l| l.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "p0.m0.ambient",
            "p0.m0.red",
            "p0.m0.green",
            "p0.m0.blue",
            "p0.m0.sun0",
            "p0.m0.sun1"
        ]
    );
}

#[test]
fn reflection_probes_round_trip_full_texture_keys_and_default_to_empty() {
    let mut b = halo3_sample();
    let old = b.to_bytes().unwrap();
    assert!(Bundle::from_bytes(&old).unwrap().manifest.reflection_probes.is_empty());
    let p = ReflectionProbe { cluster: 4, position: [-4.5, 1.0, 2.0], key: 0xfedc_ba98_7654_3210 };
    b.manifest.reflection_probes.push(p);
    let back = Bundle::from_bytes(&b.to_bytes().unwrap()).unwrap();
    assert_eq!(back.manifest.reflection_probes, [p]);
    assert!(Bundle::from_bytes(&halo2_sample().to_bytes().unwrap()).unwrap().manifest.reflection_probes.is_empty());
}

#[test]
fn halo3_bundle_round_trips_with_charts_and_a_stream() {
    let dir = tmp("halo3");
    let b = halo3_sample();
    let path = path_for(&dir, "guardian", 0, &b.manifest.state_hash);
    b.write(&path).unwrap();
    let back = Bundle::read(&path).unwrap();
    assert_eq!(back.manifest.basis, Basis::Halo3);
    assert_eq!(back.sh_pages, b.sh_pages);
    assert_eq!(back.streams, b.streams);
    assert_eq!(back.manifest.charts, b.manifest.charts);
    assert_eq!(
        back.manifest.streams,
        [StreamShape {
            index: 2,
            vertices: 5
        }]
    );
    let names: Vec<&str> = back
        .manifest
        .layers
        .iter()
        .map(|l| l.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "p0.m0.sh0",
            "p0.m0.sh1",
            "p0.m0.sh2",
            "p0.m0.sh3",
            "v2.sh0",
            "v2.sh1",
            "v2.sh2",
            "v2.sh3"
        ]
    );
    assert_eq!(back.manifest.layers[0].bytes, 8 * 32);
    assert_eq!(back.manifest.layers[4].bytes, 8 * 5);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn halo2_bundle_round_trips_a_vertex_stream() {
    let mut b = halo2_sample();
    let mut rng = Rng::new(17);
    b.streams.push(Stream {
        index: 4,
        data: StreamData::Halo2(halo2_level(&mut rng, 6, 2)),
    });
    b.manifest.charts.push(Chart {
        owner: Owner::Instance,
        index: 1,
        page: None,
        stream: Some(4),
    });
    let back = Bundle::from_bytes(&b.to_bytes().unwrap()).unwrap();
    assert_eq!(back.streams, b.streams);
    assert_eq!(back.pages, b.pages);
    assert_eq!(back.manifest.layers.len(), 2 * 2 * 6 + 2 * 2 + 6);
}

/// A page's shade layers follow its base mips, mip by mip, a sun each,
/// at two bytes a texel.
#[test]
fn shade_layers_follow_their_page_and_are_named() {
    let b = Bundle::from_bytes(&halo2_sample().to_bytes().unwrap()).unwrap();
    let names: Vec<(&str, u64)> = b.manifest.layers[12..16]
        .iter()
        .map(|l| (l.name.as_str(), l.bytes))
        .collect();
    assert_eq!(
        names,
        [
            ("p0.m0.shade0", 48),
            ("p0.m0.shade1", 48),
            ("p0.m1.shade0", 12),
            ("p0.m1.shade1", 12)
        ]
    );
    assert_eq!(b.manifest.layers[16].name, "p3.m0.ambient");
    assert_eq!(b.pages[0].shade.as_ref().unwrap().bytes(), 2 * (48 + 12));
}

/// A shade layer must sit inside its page at a density the arm knows, or
/// be one texel; a Halo 3 page has none.
#[test]
fn a_shade_layer_of_the_wrong_shape_is_refused() {
    let shaped = |crop: [u32; 4], width: u32, height: u32| {
        let mut b = halo2_sample();
        let s = b.pages[0].shade.as_mut().unwrap();
        s.crop = crop;
        s.width = width;
        s.height = height;
        let n = (width * height) as usize;
        let m = ((width >> 1).max(1) * (height >> 1).max(1)) as usize;
        s.mips = vec![vec![vec![[0; 2]; n]; 2], vec![vec![[0; 2]; m]; 2]];
        b.to_bytes()
    };
    assert!(shaped([1, 0, 3, 2], 6, 4).is_ok());
    assert!(shaped([0, 0, 4, 2], 32, 16).is_ok());
    assert!(shaped([1, 0, 3, 2], 1, 1).is_ok(), "one texel");
    assert!(matches!(shaped([2, 0, 3, 2], 6, 4), Err(BundleError::BadSize(_))), "past the page");
    assert!(matches!(shaped([1, 0, 3, 2], 9, 6), Err(BundleError::BadSize(_))), "density 3");
    assert!(matches!(shaped([1, 0, 3, 2], 6, 6), Err(BundleError::BadSize(_))), "not square");
    assert!(matches!(shaped([1, 0, 3, 2], 48, 32), Err(BundleError::BadSize(_))), "density 16");
    let mut b = halo2_sample();
    b.pages[0].shade.as_mut().unwrap().mips[1].pop();
    assert!(matches!(b.to_bytes(), Err(BundleError::BadSize(_))), "a sun short");
}

/// "Density per page": a version 2 bundle, written before the shade layer,
/// is refused by name, and its reason says to bake it again, which the
/// game's log carries with the bake command (`relight::load_bundle`).
#[test]
fn a_version_2_bundle_is_refused_by_name() {
    let dir = tmp("outdated");
    let b = halo2_sample();
    let mut bytes = b.to_bytes().unwrap();
    bytes[4..8].copy_from_slice(&2u32.to_le_bytes());
    let err = Bundle::from_bytes(&bytes).unwrap_err();
    assert!(matches!(err, BundleError::Outdated { found: 2 }), "{err:?}");
    let text = err.to_string();
    assert!(text.contains("version 2") && text.contains("bake it again"), "{text}");
    let path = path_for(&dir, "bloodgulch", 1, &b.manifest.state_hash);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, &bytes).unwrap();
    assert!(matches!(Bundle::read_manifest(&path), Err(BundleError::Outdated { found: 2 })));
    assert!(matches!(Bundle::read(&path), Err(BundleError::Outdated { found: 2 })));
    // A bake of the current layout beside it supersedes it.
    let mut new = b.clone();
    new.manifest.state_hash = Sha256::of(b"rebaked");
    let new_path = path_for(&dir, "bloodgulch", 1, &new.manifest.state_hash);
    new.write(&new_path).unwrap();
    assert_eq!(Bundle::superseded(&new_path).unwrap(), vec![path]);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_wrong_basis_and_bad_charts_are_refused() {
    // a Halo 3 bundle lists no suns
    let mut b = halo3_sample();
    b.manifest.suns.push(Sun {
        sky: 0,
        light: 0,
        direction: [0.0, 0.0, 1.0],
        colour: [0.0; 3],
    });
    assert!(matches!(b.to_bytes(), Err(BundleError::BadManifest(_))));
    // pages of the other basis
    let mut b = halo3_sample();
    b.pages = halo2_sample().pages;
    assert!(matches!(b.to_bytes(), Err(BundleError::BadManifest(_))));
    let mut b = halo2_sample();
    b.sh_pages = halo3_sample().sh_pages;
    assert!(matches!(b.to_bytes(), Err(BundleError::BadManifest(_))));
    // a stream of the other basis
    let mut b = halo2_sample();
    b.streams = halo3_sample().streams;
    assert!(matches!(b.to_bytes(), Err(BundleError::BadManifest(_))));
    // a chart naming a page the bundle has not, or both a page and a stream
    let mut b = halo3_sample();
    b.manifest.charts[0].page = Some(9);
    assert!(matches!(b.to_bytes(), Err(BundleError::BadManifest(_))));
    let mut b = halo3_sample();
    b.manifest.charts[0].stream = Some(2);
    assert!(matches!(b.to_bytes(), Err(BundleError::BadManifest(_))));
    // a short layer
    let mut b = halo3_sample();
    b.sh_pages[0].mips[0].sh[2].pop();
    assert!(matches!(b.to_bytes(), Err(BundleError::BadSize(_))));
}

#[test]
fn a_flipped_byte_is_refused_by_its_digest() {
    let bytes = halo2_sample().to_bytes().unwrap();
    let mlen = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let mut bad = bytes.clone();
    bad[HEADER + mlen + 5] ^= 1;
    assert!(matches!(
        Bundle::from_bytes(&bad),
        Err(BundleError::BadDigest { layer }) if layer == "p0.m0.ambient"
    ));
    // a flip in the last layer is caught too
    let mut bad = bytes;
    *bad.last_mut().unwrap() ^= 0x80;
    assert!(matches!(
        Bundle::from_bytes(&bad),
        Err(BundleError::BadDigest { .. })
    ));
    let mut bad = halo3_sample().to_bytes().unwrap();
    *bad.last_mut().unwrap() ^= 1;
    assert!(matches!(
        Bundle::from_bytes(&bad),
        Err(BundleError::BadDigest { layer }) if layer == "v2.sh3"
    ));
}

#[test]
fn wrong_magic_version_and_size_are_named() {
    let bytes = halo2_sample().to_bytes().unwrap();
    let mut bad = bytes.clone();
    bad[0] = b'X';
    assert!(matches!(
        Bundle::from_bytes(&bad),
        Err(BundleError::BadMagic)
    ));
    let mut bad = bytes.clone();
    bad[4..8].copy_from_slice(&(VERSION + 1).to_le_bytes());
    assert!(matches!(
        Bundle::from_bytes(&bad),
        Err(BundleError::BadVersion { found }) if found == VERSION + 1
    ));
    // the first layout's files are refused by their version
    let mut bad = bytes.clone();
    bad[4..8].copy_from_slice(&1u32.to_le_bytes());
    assert!(matches!(
        Bundle::from_bytes(&bad),
        Err(BundleError::Outdated { found: 1 })
    ));
    assert!(matches!(
        Bundle::from_bytes(&bytes[..bytes.len() - 1]),
        Err(BundleError::BadSize(_))
    ));
    let mut long = bytes;
    long.push(0);
    assert!(matches!(
        Bundle::from_bytes(&long),
        Err(BundleError::BadSize(_))
    ));
    let mut b = halo2_sample();
    b.pages[0].mips[0].ambient.pop();
    assert!(matches!(b.to_bytes(), Err(BundleError::BadSize(_))));
    let mut b = halo2_sample();
    b.manifest.scale = 3;
    assert!(matches!(b.to_bytes(), Err(BundleError::BadSize(_))));
}

// ---------------------------------------------------------------------------
// The evaluator, against the formulas worked by hand.

fn close(a: [f32; 3], b: [f32; 3], tol: f32) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() <= tol * (1.0 + b[i].abs()))
}

/// A one-texel Halo 2 bundle with exact layer values.
fn halo2_texel(ambient: [f32; 3], vectors: [[f32; 3]; 3], sun: [f32; 4]) -> Bundle {
    let s = |v: [f32; 3], w: f32| [v[0], v[1], v[2], w].map(snorm8_pack);
    let manifest = Manifest::new(
        "m",
        0,
        0,
        0,
        Sha256::of(b""),
        "t",
        1,
        vec![Sun {
            sky: 0,
            light: 0,
            direction: [0.0, 0.0, 1.0],
            colour: [0.0; 3],
        }],
    );
    Bundle::halo2(
        manifest,
        vec![Page {
            index: 5,
            width: 1,
            height: 1,
            mips: vec![Level {
                ambient: vec![rgb9e5_pack(ambient)],
                sh: vectors.map(|v| vec![s(v, 0.0)]),
                suns: vec![vec![s([sun[0], sun[1], sun[2]], sun[3])]],
            }],
            shade: None,
        }],
    )
}

/// The arm's shade on the CPU: on the edge one half, a soft texel gives
/// its `V` back, a page with no shade layer draws `sun.w`, and the filter
/// between two texels finds an edge between them.
#[test]
fn the_drawn_shade_is_rebuilt_from_d_and_p() {
    use irradiance::{inverse_smoothstep, shade_of, smoothstep, soft_texel, unorm_pack, unorm_pair};
    assert_eq!(shade_of([0.5, 0.0], 1.0, 0.0), 0.5);
    assert_eq!(shade_of([0.75, 0.0], 1.0, 0.0), 1.0);
    assert_eq!(shade_of([0.25, 0.0], 1.0, 0.0), 0.0);
    // a pixel floor of one shade texel: two shade texels in, half lit
    let sd = 1.0 / (2.0 * SHADE_SPREAD);
    assert!((shade_of([0.5 + sd, 0.0], 1.0, 1.0) - 1.0).abs() < 1e-6);
    assert!((shade_of([0.5 + sd * 0.5, 0.0], 1.0, 1.0) - smoothstep(-1.0, 1.0, 0.5)).abs() < 1e-6);
    for v in [0.0f32, 0.1, 0.37, 0.5, 0.8, 1.0] {
        assert!((smoothstep(0.0, 1.0, inverse_smoothstep(v)) - v).abs() < 1e-5, "{v}");
        assert!((shade_of(soft_texel(v), 1.0, 0.0) - v).abs() < 1e-5, "{v}");
        let stored = shade_of(unorm_pair(unorm_pack(soft_texel(v))), 1.0, 0.0);
        assert!((stored - v).abs() < 0.01, "{v}: {stored}");
    }
    let mut b = halo2_texel([0.0; 3], [[0.0; 3]; 3], [0.0, 0.0, 1.0, 0.5]);
    let half = b.drawn_shade(5, 0, [0.5, 0.5], 1.0, 0.0).unwrap();
    assert!((half - snorm8_unpack(snorm8_pack(0.5))).abs() < 1e-6, "{half}");
    assert_eq!(b.drawn_shade(5, 1, [0.5, 0.5], 1.0, 0.0), None);
    // Two shade texels at density 2 over the page's one texel's left
    // half... the crop is the whole one-texel page: shade texel 0 lit two
    // shade texels from the edge, texel 1 shaded two from it.
    let (lit, dark) = (0.5 + 2.0 * sd, 0.5 - 2.0 * sd);
    b.pages[0].shade = Some(Shade {
        crop: [0, 0, 1, 1],
        width: 2,
        height: 2,
        mips: vec![vec![vec![unorm_pack([lit, 0.0]), unorm_pack([dark, 0.0]), unorm_pack([lit, 0.0]), unorm_pack([dark, 0.0])]]],
    });
    let b = Bundle::from_bytes(&b.to_bytes().unwrap()).unwrap();
    let at = |u: f32| b.drawn_shade(5, 0, [u, 0.5], 1.0, 0.0).unwrap();
    assert_eq!((at(0.1), at(0.9)), (1.0, 0.0));
    assert_eq!(at(0.45), 1.0);
    assert_eq!(at(0.55), 0.0);
}

const AT5: Texel = Texel {
    page: 5,
    mip: 0,
    x: 0,
    y: 0,
};

#[test]
fn halo2_texel_on_its_flat_normal_is_its_ambient_plus_the_sun() {
    // ambient (1, 2, 4), vectors anything, the sun straight up with V 1,
    // colour (0.5, 0.25, 0): on the flat normal the vector term is zero
    let b = halo2_texel(
        [1.0, 2.0, 4.0],
        [[0.5, 0.0, 0.0], [0.0, -0.5, 0.0], [0.25, 0.25, 0.0]],
        [0.0, 0.0, 1.0, 1.0],
    );
    let e = irradiance(&b, AT5, [0.0, 0.0, 1.0], &[[0.5, 0.25, 0.0]]).unwrap();
    assert!(close(e, [1.5, 2.25, 4.0], 1e-6), "{e:?}");
    // with no sun colour the sun adds nothing
    let e = irradiance(&b, AT5, [0.0, 0.0, 1.0], &[]).unwrap();
    assert!(close(e, [1.0, 2.0, 4.0], 1e-6), "{e:?}");
}

#[test]
fn halo2_texel_tilted_follows_its_vectors() {
    // n = (0.6, 0, 0.8): n - z = (0.6, 0, -0.2). Stored red vector
    // (127/127 = 1, 0, 0) gives 1 + 4 * 0.6 = 3.4 times ambient; green
    // (0, 0, 0.5 -> 64/127) gives 1 + 4 * (-0.2 * 64/127); blue zero is 1.
    // The sun at (0, 0, 1), V = 0.5 (64/127), colour 1: cos 0.8.
    let b = halo2_texel(
        [1.0, 1.0, 1.0],
        [[1.0, 0.0, 0.0], [0.0, 0.0, 0.5], [0.0; 3]],
        [0.0, 0.0, 1.0, 0.5],
    );
    let v = 64.0 / 127.0;
    let want = [
        3.4 + 0.8 * v,
        1.0 + 4.0 * (-0.2 * v) + 0.8 * v,
        1.0 + 0.8 * v,
    ];
    let e = irradiance(&b, AT5, [0.6, 0.0, 0.8], &[[1.0; 3]]).unwrap();
    assert!(close(e, want, 1e-5), "{e:?} {want:?}");
    // facing away from the sun drops its term
    let e = irradiance(&b, AT5, [0.0, 0.0, -1.0], &[[1.0; 3]]).unwrap();
    assert!(
        close(e, [1.0 - 8.0 * 0.0, 1.0 - 8.0 * v, 1.0], 1e-5),
        "{e:?}"
    );
}

fn halo3_texel(sh: [[f32; 3]; 4], dominant: [f32; 3]) -> Bundle {
    let mut b = halo3_sample();
    b.streams.clear();
    b.manifest.charts.truncate(1);
    let w = [dominant[0], dominant[1], dominant[2], 0.0];
    b.sh_pages = vec![ShPage {
        index: 0,
        width: 1,
        height: 1,
        mips: vec![ShLevel {
            sh: std::array::from_fn(|k| vec![[sh[k][0], sh[k][1], sh[k][2], w[k]].map(f16_pack)]),
        }],
    }];
    b
}

const AT0: Texel = Texel {
    page: 0,
    mip: 0,
    x: 0,
    y: 0,
};

#[test]
fn halo3_band_zero_alone_is_flat() {
    // L00 = 1 a channel, no linear part, no dominant light:
    // E = pi Y00 L00 = 0.886227 whatever the normal
    let b = halo3_texel([[1.0, 2.0, 0.5], [0.0; 3], [0.0; 3], [0.0; 3]], [0.0; 3]);
    for n in [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]] {
        let e = irradiance(&b, AT0, n, &[]).unwrap();
        assert!(
            close(e, [0.886227, 1.772454, 0.4431135], 1e-6),
            "{n:?} {e:?}"
        );
    }
}

#[test]
fn halo3_a_projected_light_leaves_only_its_cosine() {
    // A white light of intensity 1 straight down onto the floor, projected
    // into linear SH: L00 = Y00, L10 = Y1 (z up), the others zero. The
    // dominant direction is (0, 0, 1); taking the projection out leaves
    // nothing, so E = pi * 0.281 * max(0, n.z).
    let y0 = 0.2820948;
    let y1 = 0.4886025;
    let b = halo3_texel([[y0; 3], [0.0; 3], [y1; 3], [0.0; 3]], [1.0, 1.0, 1.0]);
    let k = std::f32::consts::PI * 0.281;
    let e = irradiance(&b, AT0, [0.0, 0.0, 1.0], &[]).unwrap();
    // f16 holds Y00 and Y1 to 2^-11 relative
    assert!(close(e, [k; 3], 2e-3), "{e:?}");
    let e = irradiance(&b, AT0, [0.6, 0.0, 0.8], &[]).unwrap();
    assert!(close(e, [k * 0.8; 3], 2e-3), "{e:?}");
    let e = irradiance(&b, AT0, [0.0, 0.0, -1.0], &[]).unwrap();
    assert!(e.iter().all(|v| v.abs() < 2e-3), "{e:?}");
}

#[test]
fn halo3_signs_follow_the_real_sh_basis() {
    // Only L11 (pair 3) for red, luminance weight 0.212656: the dominant
    // direction is (-L11, -L1-1, L10) = -x. With no dominant intensity,
    // E_red(n) = 0.886227 * 0 - 1.023328 * n.x * L11.
    let b = halo3_texel([[0.0; 3], [0.0; 3], [0.0; 3], [1.0, 0.0, 0.0]], [0.0; 3]);
    let e = irradiance(&b, AT0, [-1.0, 0.0, 0.0], &[]).unwrap();
    assert!(close(e, [1.023328, 0.0, 0.0], 1e-6), "{e:?}");
    match b.sample(AT0).unwrap() {
        Sample::Halo3 { sh, .. } => {
            assert_eq!(irradiance::dominant_direction(&sh), Some([-1.0, 0.0, 0.0]))
        }
        s => panic!("{s:?}"),
    }
    // L1-1 (pair 1) points along -y; L10 (pair 2) along +z
    let b = halo3_texel([[0.0; 3], [0.0, 0.5, 0.0], [0.0; 3], [0.0; 3]], [0.0; 3]);
    let e = irradiance(&b, AT0, [0.0, -1.0, 0.0], &[]).unwrap();
    assert!(close(e, [0.0, 1.023328 * 0.5, 0.0], 1e-6), "{e:?}");
    let b = halo3_texel([[0.0; 3], [0.0; 3], [0.0, 0.0, 2.0], [0.0; 3]], [0.0; 3]);
    let e = irradiance(&b, AT0, [0.0, 0.0, 1.0], &[]).unwrap();
    assert!(close(e, [0.0, 0.0, 2.046656], 1e-6), "{e:?}");
}

#[test]
fn halo3_mixed_texel_matches_the_shader_by_hand() {
    // L00 = (2, 2, 2), L1-1 = 0, L10 = (1, 1, 1), L11 = 0, dominant
    // (0.5, 0.5, 0.5): direction +z. Projection out: L00' = 2 - 0.5 Y00,
    // L10' = 1 - 0.5 Y1. On n = +z:
    // E = 0.886227 L00' + 1.023328 L10' + pi 0.281 * 0.5.
    let b = halo3_texel([[2.0; 3], [0.0; 3], [1.0; 3], [0.0; 3]], [0.5; 3]);
    let want = 0.886227 * (2.0 - 0.5 * 0.2820948)
        + 1.023328 * (1.0 - 0.5 * 0.4886025)
        + std::f32::consts::PI * 0.281 * 0.5;
    let e = irradiance(&b, AT0, [0.0, 0.0, 1.0], &[]).unwrap();
    assert!(close(e, [want; 3], 1e-5), "{e:?} {want}");
    // sideways the cosine and band 1 vanish
    let want = 0.886227 * (2.0 - 0.5 * 0.2820948);
    let e = irradiance(&b, AT0, [1.0, 0.0, 0.0], &[]).unwrap();
    assert!(close(e, [want; 3], 1e-5), "{e:?} {want}");
}

#[test]
fn a_texel_the_bundle_has_not_is_none() {
    let b = halo3_sample();
    assert!(
        b.sample(Texel {
            page: 0,
            mip: 0,
            x: 8,
            y: 0
        })
        .is_none()
    );
    assert!(
        b.sample(Texel {
            page: 0,
            mip: 1,
            x: 0,
            y: 0
        })
        .is_none()
    );
    assert!(
        b.sample(Texel {
            page: 1,
            mip: 0,
            x: 0,
            y: 0
        })
        .is_none()
    );
    assert!(
        b.sample(Texel {
            page: 0,
            mip: 0,
            x: 7,
            y: 3
        })
        .is_some()
    );
    let b = halo2_sample();
    // page 3 mip 1 is 1 x 1
    assert!(
        b.sample(Texel {
            page: 3,
            mip: 1,
            x: 0,
            y: 0
        })
        .is_some()
    );
    assert!(
        b.sample(Texel {
            page: 3,
            mip: 1,
            x: 1,
            y: 0
        })
        .is_none()
    );
}

#[test]
fn a_bundles_manifest_reads_without_its_layers() {
    let dir = tmp("manifest");
    let b = halo3_sample();
    let path = path_for(&dir, "guardian", 0, &b.manifest.state_hash);
    b.write(&path).unwrap();
    let m = Bundle::read_manifest(&path).unwrap();
    let full = Bundle::read(&path).unwrap();
    assert_eq!(m, full.manifest);
    assert_eq!((m.basis, m.structure_checksum), (Basis::Halo3, 0x120c_1512));
    // A file that is no bundle is refused by its magic.
    let other = dir.join("other.h2lm");
    fs::write(&other, b"not a bundle at all").unwrap();
    assert!(matches!(Bundle::read_manifest(&other), Err(BundleError::BadMagic)));
    fs::remove_dir_all(&dir).unwrap();
}

/// A second import of the same BSP writes a new file (its name is the
/// state hash): the old one of the same basis and structure checksum is
/// superseded, one of another checksum is not, and the kept one never.
#[test]
fn a_new_bundle_supersedes_the_old_one_of_its_structure() {
    let dir = tmp("superseded");
    let old = halo3_sample();
    let old_path = path_for(&dir, "guardian", 0, &Sha256::of(b"old import"));
    old.write(&old_path).unwrap();
    let mut other = halo3_sample();
    other.manifest.structure_checksum ^= 1;
    let other_path = path_for(&dir, "guardian", 0, &Sha256::of(b"other structure"));
    other.write(&other_path).unwrap();
    let new_path = path_for(&dir, "guardian", 0, &Sha256::of(b"new import"));
    halo3_sample().write(&new_path).unwrap();
    assert_eq!(Bundle::superseded(&new_path).unwrap(), vec![old_path.clone()]);
    assert_eq!(Bundle::superseded(&old_path).unwrap(), vec![new_path]);
}

/// A converted level's import and our bake of it share a directory and a
/// basis: a new import never removes our bake, nor our bake the import,
/// and `of_structure` finds both, newest first.
#[test]
fn an_import_and_our_bake_of_the_level_live_side_by_side() {
    let dir = tmp("import-and-ours");
    let import = halo3_sample();
    let import_path = path_for(&dir, "guardian", 0, &Sha256::of(b"import"));
    import.write(&import_path).unwrap();
    let mut ours = halo3_sample();
    ours.manifest.tier = "standard".into();
    ours.manifest.state_hash = Sha256::of(b"ours");
    let ours_path = path_for(&dir, "guardian", 0, &Sha256::of(b"ours"));
    ours.write(&ours_path).unwrap();
    assert!(import.manifest.is_import() && !ours.manifest.is_import());
    assert_eq!(Bundle::superseded(&import_path).unwrap(), Vec::<PathBuf>::new());
    assert_eq!(Bundle::superseded(&ours_path).unwrap(), Vec::<PathBuf>::new());
    let found = of_structure(&dir, 0, 0x120c_1512, Basis::Halo3);
    assert_eq!(found.len(), 2);
    assert_eq!(found.iter().filter(|(_, m)| m.is_import()).count(), 1);
    assert!(of_structure(&dir, 0, 0x120c_1513, Basis::Halo3).is_empty(), "another structure");
    assert!(of_structure(&dir, 0, 0x120c_1512, Basis::Halo2).is_empty(), "another basis");
    assert!(of_structure(&dir, 1, 0x120c_1512, Basis::Halo3).is_empty(), "another BSP");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_play_copy_takes_the_levels_own_bake_else_its_last() {
    let dir = tmp("last-bake");
    let bake = |map: &str, checksum: u32, structure: u32, bsp: u16, transfer: Option<Transfer>| {
        let state = Sha256::of(format!("{map} {checksum} {structure}").as_bytes());
        let mut m = Manifest::new(map, checksum, structure, bsp, state, "draft", 1, Vec::new());
        m.transfer = transfer;
        let path = path_for(&dir, map, bsp, &state);
        Bundle::halo2(m, Vec::new()).write(&path).unwrap();
        path
    };
    let linear = Some(Transfer::Linear);
    let structures = BTreeMap::from([(0, 70), (1, 71)]);
    let last = |own: u32| last_bake(&dir, "mistbox", own, &structures);
    assert_eq!(last(1), None);
    // None of these lights the level as it is built.
    bake("mistbox", 2, 69, 0, linear);
    bake("mistbox", 3, 70, 1, linear);
    bake("mistbox", 4, 70, 0, None);
    bake("other", 5, 70, 0, linear);
    assert_eq!(last(1), None);

    let first = bake("mistbox", 6, 70, 0, linear);
    fs::File::options().write(true).open(first).unwrap().set_modified(std::time::UNIX_EPOCH).unwrap();
    assert_eq!(last(1), Some(6));
    bake("mistbox", 7, 71, 1, linear);
    assert_eq!(last(1), Some(7), "the newest, of whichever BSP");
    assert_eq!(last(6), Some(6), "the level as it is saved has one");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_bake_of_some_pages_takes_the_rest_from_the_bundle_before() {
    let before = halo2_sample();
    // The new bake made page 3 only, 3 by 3, and kept the order it was asked in.
    let mut now = Bundle::halo2(before.manifest.clone(), vec![before.pages[1].clone()]);
    now.pages[0].mips[0].ambient[0] ^= 1;
    let all = [(0, [4, 2]), (3, [3, 3])];
    assert_eq!(now.carry_pages_from(&before, &all), Ok(1));
    assert_eq!(now.pages[0], before.pages[0], "page 0 is carried whole, shade included");
    assert_ne!(now.pages[1], before.pages[1], "page 3 is the new bake's");
    assert_eq!(now.pages.iter().map(|p| p.index).collect::<Vec<_>>(), [0, 3]);
    let back = Bundle::from_bytes(&now.to_bytes().expect("the carried bundle writes")).unwrap();
    assert_eq!(back.manifest.carried, [0], "and says which pages are the earlier state's");
    assert!(before.manifest.carried.is_empty(), "a whole bake carries none");
}

#[test]
fn a_bundle_is_refiled_under_a_state_that_left_its_lighting_alone() {
    let dir = tmp("refile");
    let bundle = halo2_sample();
    let (was, is) = (bundle.manifest.state_hash, Sha256::of(b"a light of another BSP moved"));
    let [from, to] = [was, is].map(|s| path_for(&dir, "bloodgulch", 1, &s));
    bundle.write(&from).unwrap();
    Bundle::refile(&from, &to, &is).unwrap();
    let back = Bundle::read(&to).unwrap();
    assert_eq!(back.manifest.state_hash, is);
    assert_eq!(back.pages, bundle.pages);
    assert!(!from.exists(), "one bundle a BSP");
    // A bake of the state that got there first is the one kept.
    let mut baked = halo2_sample();
    baked.manifest.tier = "final".into();
    baked.write(&from).unwrap();
    Bundle::refile(&to, &from, &was).unwrap();
    assert_eq!(Bundle::read_manifest(&from).unwrap().tier, "final");
    assert!(!to.exists());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn pages_are_not_carried_that_changed_size_or_are_missing() {
    let before = halo2_sample();
    let mut now = Bundle::halo2(before.manifest.clone(), vec![before.pages[1].clone()]);
    assert!(now.carry_pages_from(&before, &[(0, [8, 2]), (3, [3, 3])]).unwrap_err().contains("page 0 is 4x2"));
    let mut now = Bundle::halo2(before.manifest.clone(), vec![before.pages[1].clone()]);
    assert!(now.carry_pages_from(&before, &[(0, [4, 2]), (3, [3, 3]), (7, [1, 1])]).unwrap_err().contains("page 7 is not"));
}

#[test]
fn the_bundle_before_serves_only_when_it_has_the_suns_density_and_bsp() {
    let m = halo2_sample().manifest;
    assert_eq!(Bundle::carry_refusal(&m, 1, 2, 2), None);
    assert!(Bundle::carry_refusal(&m, 0, 2, 2).unwrap().contains("BSP 1"));
    assert!(Bundle::carry_refusal(&m, 1, 1, 2).unwrap().contains("2 suns"));
    assert!(Bundle::carry_refusal(&m, 1, 2, 1).unwrap().contains("2x"));
}

#[test]
fn packed_charts_round_trip_and_a_chart_off_its_page_is_refused() {
    let mut b = halo2_sample();
    // Page 0 is 4 by 2 at 2x: retail 2 by 1. Its right retail texel,
    // doubled, on the page's left half.
    let chart = ChartRemap { page: 0, rect: [1, 0, 2, 1], at: [0, 0], scale: 2.0 };
    b.manifest.packed = vec![chart];
    let back = Bundle::from_bytes(&b.to_bytes().unwrap()).unwrap();
    assert_eq!(back.manifest.packed, vec![chart]);
    // Retail (0.75, 0.5) is in the chart: the bundle's (0.25, 0.5).
    let uv = back.page_uv(0, [0.75, 0.5]).unwrap();
    assert!((uv[0] - 0.25).abs() < 1e-6 && (uv[1] - 0.5).abs() < 1e-6, "{uv:?}");
    assert_eq!(back.page_uv(3, [0.75, 0.5]), Some([0.75, 0.5]), "a page with no charts keeps its coordinates");
    assert_eq!(back.page_uv(9, [0.5, 0.5]), None);
    for bad in [
        ChartRemap { page: 0, rect: [1, 0, 2, 1], at: [3, 0], scale: 2.0 },
        ChartRemap { page: 0, rect: [1, 0, 3, 1], at: [0, 0], scale: 1.0 },
        ChartRemap { page: 7, rect: [0, 0, 1, 1], at: [0, 0], scale: 1.0 },
        ChartRemap { page: 0, rect: [0, 0, 1, 1], at: [0, 0], scale: f32::NAN },
    ] {
        b.manifest.packed = vec![bad];
        let refused = match b.to_bytes() {
            Err(_) => true,
            Ok(bytes) => Bundle::from_bytes(&bytes).is_err(),
        };
        assert!(refused, "{bad:?}");
    }
}

#[test]
fn a_page_is_not_carried_from_a_bundle_whose_charts_lie_elsewhere() {
    let previous = halo2_sample();
    let mut now = halo2_sample();
    now.pages.retain(|p| p.index == 3);
    now.manifest.packed = vec![ChartRemap { page: 0, rect: [0, 0, 1, 1], at: [0, 0], scale: 2.0 }];
    let all = [(0, [4, 2]), (3, [3, 3])];
    let err = now.clone().carry_pages_from(&previous, &all).unwrap_err();
    assert!(err.contains("page 0"), "{err}");
    now.manifest.packed.clear();
    assert_eq!(now.carry_pages_from(&previous, &all), Ok(1));
}
