//! The Halo 1 family's foundation (docs/rewrites/native-render/h1-shaders.md,
//! slice 1) on an invented map: every material naming one of the nine groups
//! gets a look, its slot and blend match the page's tables, the blend and
//! fade tables compute what their names say, the WGSL validates, and the
//! pipeline cache builds once per key. Invented tags only, no game data.

use map::{FourCC, TagId};
use native_render::h1::blend::{self, Blend, FadeMode};
use native_render::h1::look::{self, Family, Origin, SortClass};
use native_render::h1::pipeline::{PipelineCache, PipelineKey};
use tags::material::{Drawn, H1Group, ShaderLibrary};
use tags::shader::Metadata;

/// An invented map: one material slot per group, in the table's order, then
/// a Halo 2 `shad` and a non-shader tag.
fn map() -> (ShaderLibrary, Vec<TagId>, TagId, TagId) {
    let ids: Vec<TagId> = (0..9).map(|i| TagId(0xe200_0000 + i)).collect();
    let shad = TagId(0xe201_0000);
    let bitm = TagId(0xe202_0000);
    let mut tags: Vec<(TagId, FourCC, u32)> =
        ids.iter().zip(H1Group::ALL).map(|(&id, g)| (id, g.fourcc(), 0)).collect();
    tags.push((shad, FourCC(*b"shad"), 0));
    tags.push((bitm, FourCC(*b"bitm"), 0));
    (ShaderLibrary::new(Metadata::new(0x8000_0000, vec![0; 16]), tags), ids, shad, bitm)
}

#[test]
fn h1_foundation_every_part_gets_a_look() {
    let (lib, ids, shad, bitm) = map();
    let mut looks = Vec::new();
    for (&id, group) in ids.iter().zip(H1Group::ALL) {
        let Ok(Drawn::Halo1 { group: g, tag }) = lib.drawn(id) else { panic!("{group:?} is not Halo 1's") };
        assert_eq!((g, tag), (group, id));
        let l = look::look(g, tag, Origin::World, false);
        assert_eq!(l.group, group);
        assert_eq!(l.family, Family::Placeholder);
        looks.push(l);
    }
    for l in &looks {
        if l.group.transparent() {
            assert_eq!(l.slot, frame_types::Slot::Transparents, "{:?}", l.group);
            assert_eq!(l.sort, Some(SortClass::World));
            assert_eq!(l.blend, Some(Blend::AlphaBlend));
            // Read depth, never write it; two-sided.
            assert!(!l.state.depth_write);
            assert_eq!(l.state.primitive.cull_mode, None);
            assert_eq!(l.state.blend, Some(blend::state(Blend::AlphaBlend)));
        } else {
            assert_eq!(l.slot, frame_types::Slot::Opaque, "{:?}", l.group);
            assert_eq!(l.sort, None);
            assert_eq!(l.blend, None);
            assert!(l.state.depth_write);
            assert_eq!(l.state.blend, None);
        }
    }
    assert_eq!(looks.iter().filter(|l| l.sort.is_some()).count(), 7);
    // An object part sorts in the object class; a shader flagged to draw
    // before the water takes `AfterLights`.
    let object = look::look(H1Group::Spla, ids[8], Origin::Object, false);
    assert_eq!(object.sort, Some(SortClass::Object));
    let early = look::look(H1Group::Swat, ids[5], Origin::World, true);
    assert_eq!(early.slot, frame_types::Slot::AfterLights);
    assert_eq!(look::look(H1Group::Senv, ids[0], Origin::World, true).slot, frame_types::Slot::Opaque);

    // A Halo 2 shader and a non-shader tag never take the Halo 1 arm.
    assert!(!matches!(lib.drawn(shad), Ok(Drawn::Halo1 { .. })));
    assert_eq!(lib.h1_group(shad), None);
    assert!(lib.drawn(bitm).is_err());
    // Looks of the same shape share a pipeline key, different shapes do not.
    assert_eq!(looks[3].key, looks[4].key);
    assert_ne!(looks[0].key, looks[3].key);
}

#[test]
fn h1_foundation_placeholder_logs_once_per_group() {
    let tag = TagId(0xe203_0000);
    for _ in 0..3 {
        look::placeholder(H1Group::Smet, tag, Origin::World, false);
    }
    let text = "halo 1 smet: no native family yet; it draws as the placeholder (base map times light)";
    assert!(!logging::once::first(format_args!("native_render\0{text}")), "the first call logged it");
    let other = "halo 1 sgla: no native family yet; it draws as the placeholder (base map times light)";
    assert!(logging::once::first(format_args!("native_render\0{other}")), "sgla was never logged");
}

/// One blend factor at a source and destination (rgb, alpha).
fn factor(f: wgpu::BlendFactor, src: [f32; 4], dst: [f32; 4], c: usize) -> f32 {
    use wgpu::BlendFactor as F;
    match f {
        F::Zero => 0.0,
        F::One => 1.0,
        F::Src => src[c],
        F::Dst => dst[c],
        F::SrcAlpha => src[3],
        F::OneMinusSrcAlpha => 1.0 - src[3],
        other => panic!("factor {other:?} is not in the table"),
    }
}

fn apply(b: Blend, src: [f32; 4], dst: [f32; 4]) -> [f32; 3] {
    use wgpu::BlendOperation as Op;
    let s = blend::state(b).color;
    let mut out = [0.0; 3];
    for c in 0..3 {
        let (a, d) = (src[c] * factor(s.src_factor, src, dst, c), dst[c] * factor(s.dst_factor, src, dst, c));
        out[c] = match s.operation {
            Op::Add => a + d,
            Op::ReverseSubtract => d - a,
            Op::Min => src[c].min(dst[c]),
            Op::Max => src[c].max(dst[c]),
            Op::Subtract => a - d,
        };
    }
    out
}

#[test]
fn h1_foundation_the_eight_blends_compute_their_names() {
    let (src, dst) = ([0.25, 0.5, 0.75, 0.5], [0.5, 0.25, 1.0, 1.0]);
    let close = |got: [f32; 3], want: [f32; 3]| {
        assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-6), "{got:?} != {want:?}");
    };
    let per = |f: &dyn Fn(usize) -> f32| [f(0), f(1), f(2)];
    close(apply(Blend::AlphaBlend, src, dst), per(&|c| src[c] * 0.5 + dst[c] * 0.5));
    close(apply(Blend::Multiply, src, dst), per(&|c| src[c] * dst[c]));
    close(apply(Blend::DoubleMultiply, src, dst), per(&|c| 2.0 * src[c] * dst[c]));
    close(apply(Blend::Add, src, dst), per(&|c| src[c] + dst[c]));
    close(apply(Blend::Subtract, src, dst), per(&|c| dst[c] - src[c]));
    close(apply(Blend::ComponentMin, src, dst), per(&|c| src[c].min(dst[c])));
    close(apply(Blend::ComponentMax, src, dst), per(&|c| src[c].max(dst[c])));
    close(apply(Blend::AlphaMultiplyAdd, src, dst), per(&|c| src[c] * 0.5 + dst[c]));
    // The shader's codes are the table's order.
    for (i, b) in Blend::ALL.iter().enumerate() {
        assert_eq!(b.code() as usize, i);
    }
}

#[test]
fn h1_foundation_fade_goes_where_each_blend_needs() {
    let (colour, alpha) = ([0.8, 0.4, 0.2], 0.6);
    // Alpha blend fades alpha; no blend's colour moves.
    assert_eq!(blend::fade(Blend::AlphaBlend, colour, alpha, 0.5), (colour, 0.3));
    // Additive blends fade towards black, multiply and min towards white,
    // double multiply towards grey.
    assert_eq!(blend::fade(Blend::Add, colour, alpha, 0.5), ([0.4, 0.2, 0.1], alpha));
    assert_eq!(blend::fade(Blend::Add, colour, alpha, 0.0).0, [0.0; 3]);
    assert_eq!(blend::fade(Blend::Multiply, colour, alpha, 0.0).0, [1.0; 3]);
    assert_eq!(blend::fade(Blend::ComponentMin, colour, alpha, 0.0).0, [1.0; 3]);
    assert_eq!(blend::fade(Blend::DoubleMultiply, colour, alpha, 0.0).0, [0.5; 3]);
    for b in Blend::ALL {
        assert_eq!(blend::fade(b, colour, alpha, 1.0), (colour, alpha), "{b:?}: factor 1 is no fade");
    }
    assert_eq!(blend::fade_factor(FadeMode::None, 0.3), 1.0);
    assert_eq!(blend::fade_factor(FadeMode::WhenPerpendicular, 0.25), 0.25);
    assert_eq!(blend::fade_factor(FadeMode::WhenParallel, 0.25), 0.75);
}

#[test]
fn h1_foundation_wgsl_validates() {
    let source = native_render::h1::source(native_render::h1::PLACEHOLDER);
    let module = naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
    // common.wgsl alone is a module of functions: it validates too.
    let common = naga::front::wgsl::parse_str(native_render::h1::COMMON).unwrap();
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
        .validate(&common)
        .unwrap();
}

#[test]
fn h1_foundation_pipelines_are_built_once_per_key() {
    let tag = TagId(1);
    let key = |g| look::look(g, tag, Origin::World, false).key;
    let mut cache = PipelineCache::<PipelineKey>::default();
    for g in H1Group::ALL {
        cache.get_or_build(key(g), |k| *k);
    }
    // Opaque (senv, soso) and transparent (the other seven) are two keys.
    assert_eq!((cache.builds(), cache.len()), (2, 2));
    cache.get_or_build(key(H1Group::Senv), |_| panic!("built twice"));
}

#[test]
fn h1_foundation_pipeline_builds_on_a_device() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let layouts = native_render::h1::pipeline::Layouts::new(&ctx.device);
    let mut cache = PipelineCache::default();
    for g in [H1Group::Senv, H1Group::Schi] {
        let l = look::look(g, TagId(1), Origin::World, false);
        cache.get_or_build(l.key, |k| {
            native_render::h1::pipeline::build(
                &ctx.device,
                &layouts,
                k,
                wgpu::TextureFormat::Rgba8Unorm,
                Some(wgpu::TextureFormat::Depth32Float),
            )
        });
    }
    assert_eq!(cache.len(), 2);
}
