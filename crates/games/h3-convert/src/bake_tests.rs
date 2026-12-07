//! Invented imports and drawn triangles only.
use super::*;
use h3_tags::shader::Halo3Shader;
use level_packs::lightmap_bundle::{Chart as BundleChart, Manifest, Owner, SkySun};

/// An import of one 4 x 4 page lit from above (`L10` up, no dominant
/// light) and one stream of three vertices, with a sky sun.
fn import() -> Bundle {
    let texel = |l00: f32, l10: f32| [[l00, l00, l00, 0.0], [0.0; 4], [l10, l10, l10, 0.0], [0.0; 4]].map(|v: [f32; 4]| v.map(f16_pack));
    let level = |n: usize, l00, l10| {
        let t = texel(l00, l10);
        ShLevel { sh: std::array::from_fn(|k| vec![t[k]; n]) }
    };
    let mut manifest = Manifest::new("guardian", 7, 0x1234_5678, 0, Sha256::of(b"import"), lm::IMPORT_TIER, 1, Vec::new());
    manifest.basis = Basis::Halo3;
    manifest.charts = vec![
        BundleChart { owner: Owner::Cluster, index: 0, page: Some(0), stream: None },
        BundleChart { owner: Owner::Instance, index: 3, page: None, stream: Some(5) },
    ];
    manifest.sky_sun = Some(SkySun { sky: 0, direction: [0.0, 0.6, 0.8], colour: [3.0, 2.0, 1.0] });
    Bundle {
        manifest,
        pages: Vec::new(),
        sh_pages: vec![ShPage { index: 0, width: 4, height: 4, mips: vec![level(16, 1.0, 0.5)] }],
        streams: vec![Stream { index: 5, data: StreamData::Halo3(level(3, 2.0, 0.0)) }],
    }
}

fn shader(page: Option<u32>, per_vertex: bool) -> MaterialTag {
    let s = Halo3Shader { page, per_vertex, ..Default::default() };
    MaterialTag { group: h3_tags::shader::GROUP.0, name: "halo3\\levels\\m".into(), bytes: s.to_bytes() }
}

fn halo2_shader() -> MaterialTag {
    MaterialTag { group: *b"shad", name: "shaders\\placeholder".into(), bytes: vec![0; 0x60] }
}

/// A floor triangle at `z` over UVs `uv`, material `m`, in cluster 0.
fn tri(m: u32, z: f32, uv: [[f32; 2]; 3]) -> DrawnTri {
    DrawnTri {
        p: [[0.0, 0.0, z], [1.0, 0.0, z], [0.0, 1.0, z]],
        normal: Some([[0.0, 0.0, 1.0]; 3]),
        lightmap_uv: uv,
        material: m,
        cluster: Some(0),
    }
}

fn materials() -> Vec<MaterialTag> {
    vec![shader(Some(0), false), shader(None, true), halo2_shader(), shader(None, false)]
}

/// The three vertices of stream 5 sit at atlas texels 0, 1 and 2.
fn atlas_uv(t: u32) -> [f32; 2] {
    lm::atlas_coordinates(t)
}

fn drawn() -> Vec<DrawnTri> {
    vec![
        tri(0, 0.0, [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]),
        tri(1, 2.0, [atlas_uv(0), atlas_uv(1), atlas_uv(2)]),
        tri(2, 4.0, [[0.0; 2]; 3]),
        tri(3, 6.0, [[0.0; 2]; 3]),
    ]
}

#[test]
fn a_bsp_with_a_stored_halo3_shader_is_claimed_and_a_halo2_one_is_not() {
    assert!(Halo3Level.claims(&materials()));
    assert!(!Halo3Level.claims(&[halo2_shader()]));
}

/// The bake's inputs from a converted level: receivers on each chart (the
/// page's triangle on page 0, each vertex lit per vertex a quad on the
/// atlas page, nothing for the unlit part or the Halo 2 one), the sky's
/// sun, and targets from the import.
/// A level whose sky stores no sun takes the sun its own lightmaps fit; one
/// whose lightmaps name none has no sun.
#[test]
fn a_level_with_no_sky_sun_takes_the_one_its_lightmaps_fit() {
    let mut im = import();
    im.manifest.sky_sun = None;
    assert!(Open::new(im.clone(), None).suns().is_empty(), "no dominant light: no sun");
    let texel = |w: f32| {
        [[0.2, 0.2, 0.2, w], [0.0, 0.0, 0.0, w], [0.5, 0.5, 0.5, w], [0.0; 4]].map(|v: [f32; 4]| v.map(f16_pack))
    };
    let t = texel(1.0);
    im.sh_pages[0].mips = vec![ShLevel { sh: std::array::from_fn(|k| vec![t[k]; 16]) }];
    let suns = Open::new(im, None).suns();
    assert_eq!(suns.len(), 1);
    assert!(suns[0].direction[2] > 0.9, "{:?}", suns[0].direction);
}

#[test]
fn a_converted_level_yields_receivers_per_chart_a_sun_and_targets() {
    let open = Open::new(import(), None);
    assert_eq!(open.atlas_page(), 1);
    let r = open.receivers(&drawn(), &materials());
    let on = |p: u32| r.mesh.tris.iter().filter(|t| t.page == p).count();
    assert_eq!(on(0), 1, "the page part");
    assert_eq!(on(1), 6, "a quad of two triangles a vertex");
    assert_eq!(r.mesh.tris.len(), 7, "nothing for the unlit part or the Halo 2 one");
    assert_eq!(r.pages, vec![PageSpec { index: 0, size: [4, 4] }, PageSpec { index: 1, size: [lm::STREAM_ATLAS_WIDTH, 1] }]);
    // Each quad covers its vertex's texel centre, about the vertex.
    let quad = &r.mesh.tris[1..3];
    let centre = [0.5 / lm::STREAM_ATLAS_WIDTH as f32, 0.5];
    assert!(quad.iter().any(|t| {
        let [a, b, c] = t.v.map(|v| v.uv);
        let s = |p: [f32; 2], q: [f32; 2]| (q[0] - p[0]) * (centre[1] - p[1]) - (q[1] - p[1]) * (centre[0] - p[0]);
        let (x, y, z) = (s(a, b), s(b, c), s(c, a));
        (x >= 0.0 && y >= 0.0 && z >= 0.0) || (x <= 0.0 && y <= 0.0 && z <= 0.0)
    }));
    assert!(quad.iter().flat_map(|t| t.v).all(|v| dot(sub(v.position, [0.0, 0.0, 2.0]), sub(v.position, [0.0, 0.0, 2.0])) <= 2.0 * QUAD_HALF * QUAD_HALF + 1e-9));
    // The sun.
    let suns = open.suns();
    assert_eq!(suns.len(), 1);
    assert_eq!(suns[0].colour, [3.0, 2.0, 1.0]);
    assert!((dot(suns[0].direction, suns[0].direction) - 1.0).abs() < 1e-5);
    // The targets: the import's irradiance under the point; up is brighter
    // than sideways on the page lit from above, and the stream's texel
    // answers on the atlas.
    let up = open.target(0, [0.5, 0.5], [0.0, 0.0, 1.0]).unwrap();
    let side = open.target(0, [0.5, 0.5], [1.0, 0.0, 0.0]).unwrap();
    assert!(up[0] > side[0] && side[0] > 0.0, "{up:?} {side:?}");
    let v = open.target(1, [1.5 / lm::STREAM_ATLAS_WIDTH as f32, 0.5], [0.0, 0.0, 1.0]).unwrap();
    assert!((v[0] - 2.0 * lm::irradiance::SH_E0).abs() < 1e-2, "{v:?}");
    assert_eq!(open.target(1, [0.9, 0.5], [0.0, 0.0, 1.0]), None, "past the streams");
    assert_eq!(open.target(9, [0.5, 0.5], [0.0, 0.0, 1.0]), None);
}

/// Our bake's pages come back as the import's layout: its pages at our
/// density, its streams from the atlas page, its charts, exposure and sky
/// sun; a page we did not bake keeps the import's.
#[test]
fn our_bundle_is_laid_out_as_the_import() {
    let open = Open::new(import(), None);
    let lit = WorldSh { sh: [[0.25; 3], [0.0; 3], [0.0; 3], [0.0; 3]], dominant: [0.0; 3] };
    let atlas = WorldPage {
        index: 1,
        width: 2 * lm::STREAM_ATLAS_WIDTH,
        height: 2,
        scale: 2,
        texels: (0..4 * lm::STREAM_ATLAS_WIDTH).map(|i| if i < 6 { lit } else { WorldSh::default() }).collect(),
    };
    let root = std::env::temp_dir();
    let key = LevelKey { map: "guardian", bsp: 0, structure_checksum: 0x1234_5678, map_checksum: 9, data_root: &root };
    let b = open.write(&[atlas], &key, Sha256::of(b"ours"), "standard").unwrap();
    assert_eq!(b.manifest.basis, Basis::Halo3);
    assert!(!b.manifest.is_import());
    assert_eq!((b.manifest.tier.as_str(), b.manifest.state_hash), ("standard", Sha256::of(b"ours")));
    assert_eq!(b.manifest.charts, import().manifest.charts);
    assert_eq!(b.manifest.sky_sun, import().manifest.sky_sun);
    assert_eq!(b.sh_pages, import().sh_pages, "page 0 not baked: the import's");
    assert_eq!(b.streams.len(), 1);
    let StreamData::Halo3(l) = &b.streams[0].data else { panic!("a Halo 3 stream") };
    assert_eq!(l.sh[0].len(), 3);
    assert_eq!(l.sh[0][2][0], f16_pack(0.25), "vertex 2 at texel (4, 0) of the doubled page");
    b.to_bytes().unwrap();
}

#[test]
fn materials_take_the_shaders_tint_and_glow() {
    let open = Open::new(import(), None);
    let mut glowing = Halo3Shader { albedo_color: [1.0, 0.5, 0.25, 1.0], ..Default::default() };
    glowing.self_illum = Some(h3_tags::shader::SelfIllum { color: [2.0, 1.0, 0.0, 1.0], intensity: 3.0, ..Default::default() });
    let tags = [
        MaterialTag { group: h3_tags::shader::GROUP.0, name: "glow".into(), bytes: glowing.to_bytes() },
        halo2_shader(),
    ];
    let m = open.materials(&tags);
    assert_eq!(m.len(), 2);
    assert!(m[0].albedo[0] > m[0].albedo[1] && m[0].albedo[1] > m[0].albedo[2], "{:?}", m[0].albedo);
    assert_eq!((m[0].emission, m[0].glow), ([6.0, 3.0, 0.0], Some(0)));
    assert_eq!((m[1].albedo, m[1].glow), ([0.5; 3], None));
}
