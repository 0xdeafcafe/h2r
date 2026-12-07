//! The lighting arm's evaluator (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "The evaluator"): `LIGHTMAP_WGSL` validates, and on the GPU it gives what
//! the CPU reference `level_packs::lightmap_bundle::Sample::irradiance` gives,
//! for both bases, and Halo 2's vectors both linear (Retail) and
//! as Hazel's non-linear L1 (Evolved, Dynamic).

mod common;

use level_packs::lightmap_bundle::Sample;
use shaders::psh::LIGHTMAP_WGSL;

const HARNESS: &str = r#"
@group(1) @binding(8) var<storage, read> hin: array<vec4f>;
@group(1) @binding(9) var<storage, read_write> hout: array<vec4f>;
@compute @workgroup_size(1)
fn harness(@builtin(global_invocation_id) id: vec3u) {
    let b = id.x * 8u;
    let k = hin[b + 7u];
    let e = xps_lightmap_irradiance(u32(hin[b].x), hin[b + 1u], hin[b + 2u], hin[b + 3u], hin[b + 4u],
        hin[b + 5u].xyz, hin[b + 6u], k.xyz, k.w, hin[b].y > 0.5);
    hout[id.x] = vec4f(e, 0.0);
}
"#;

#[test]
fn the_evaluator_validates() {
    common::check(&format!("{LIGHTMAP_WGSL}{HARNESS}"));
}

fn unit(rng: &mut common::Rng) -> [f32; 3] {
    loop {
        let v = [rng.f(-1.0, 1.0), rng.f(-1.0, 1.0), rng.f(-1.0, 1.0)];
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if l > 0.1 && l <= 1.0 {
            return v.map(|x| x / l);
        }
    }
}

#[test]
fn gpu_matches_the_cpu_reference_in_both_bases() {
    let Some(gpu) = common::gpu() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let mut rng = common::Rng(0x5eed_1a6e);
    let (mut input, mut want) = (Vec::new(), Vec::new());
    for i in 0..256 {
        let halo3 = i % 2 == 1;
        // Half the Halo 2 texels take Hazel's evaluator (Evolved, Dynamic).
        let soft = !halo3 && i % 4 == 2;
        let t: [[f32; 4]; 4] = std::array::from_fn(|k| {
            std::array::from_fn(|c| match (halo3, k) {
                (false, 0) => rng.f(0.0, 8.0),
                (false, _) => rng.f(-1.0, 1.0),
                (true, _) if c == 3 && k == 3 => 0.0,
                (true, _) => rng.f(-4.0, 4.0),
            })
        });
        let n = unit(&mut rng);
        let s = unit(&mut rng);
        let sun = [s[0], s[1], s[2], rng.f(0.0, 1.0)];
        let k = [rng.f(0.0, 3.0), rng.f(0.0, 3.0), rng.f(0.0, 3.0)];
        let rgb = |v: [f32; 4]| [v[0], v[1], v[2]];
        let sample = if halo3 {
            Sample::Halo3 {
                sh: t.map(rgb),
                dominant: [t[0][3], t[1][3], t[2][3]],
            }
        } else {
            Sample::Halo2 {
                ambient: rgb(t[0]),
                vectors: [rgb(t[1]), rgb(t[2]), rgb(t[3])],
                suns: vec![sun],
            }
        };
        want.push(sample.irradiance_look(n, &[k], soft));
        input.extend([f32::from(u8::from(halo3)), f32::from(u8::from(soft)), 0.0, 0.0]);
        for v in t {
            input.extend(v);
        }
        input.extend([n[0], n[1], n[2], 0.0]);
        input.extend(sun);
        // Retail's shade is the sun layer's V
        input.extend([k[0], k[1], k[2], sun[3]]);
    }
    let src = format!("{LIGHTMAP_WGSL}{HARNESS}");
    common::check(&src);
    let out = gpu.run(
        &src,
        "harness",
        0,
        &[0u8; 16],
        &input,
        want.len() * 4,
        want.len() as u32,
    );
    for (i, w) in want.iter().enumerate() {
        let g = &out[i * 4..i * 4 + 3];
        for c in 0..3 {
            assert!(
                common::close(g[c], w[c], 1e-4),
                "case {i} channel {c}: gpu {} cpu {}",
                g[c],
                w[c]
            );
        }
    }
}
