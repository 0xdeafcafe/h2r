//! String ids, shader tags and the material census: hermetic checks, then
//! the owner's disc.

use xenos_ucode::ShaderKind;

use crate::material::{self, FAMILIES};
use crate::shader::{self, kind_of, object_size};
use crate::tests::image;
use crate::{FourCc, def, disc, string_index};

fn fourcc(s: &str) -> FourCc {
    FourCc::new(s).unwrap()
}

#[test]
fn string_ids_map_set_and_index_to_the_global_table() {
    // Set 0 below its split indexes the table directly.
    assert_eq!(string_index(0x0000_0001), Some(1));
    assert_eq!(string_index(0x0000_04b6), Some(0x4b6));
    // Set 0 from the split continues after the other sets.
    assert_eq!(string_index(0x0000_04b7), Some(0xc11));
    assert_eq!(string_index(0x0000_0611), Some(0x611 - 0x4b7 + 0xc11));
    // Other sets start where the table puts them; the length byte is ignored.
    assert_eq!(string_index(0x0001_0000), Some(0x4b7));
    assert_eq!(string_index(0x2a08_0003), Some(0xc07));
    assert_eq!(string_index(0x0009_0000), None);
}

#[test]
fn shader_groups_have_definitions_and_kinds() {
    for (code, kind) in [("pixl", ShaderKind::Pixel), ("vtsh", ShaderKind::Vertex)] {
        let g = def::group(fourcc(code)).unwrap();
        assert_eq!(g.root.size, 0x20);
        assert!(
            g.root.index("entry_points").is_some() && g.root.index("compiled_shaders").is_some()
        );
        assert_eq!(kind_of(fourcc(code)), Some(kind));
    }
    assert_eq!(kind_of(fourcc("rmsh")), None);
    assert_eq!(
        (
            object_size(ShaderKind::Pixel),
            object_size(ShaderKind::Vertex)
        ),
        (0x28, 0x368)
    );
    assert_eq!(material::ENTRY_POINTS[5], "static_sh");
}

// ---------------------------------------------------------------------------
// The owner's disc.

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_every_guardian_shader_disassembles_with_no_unknown_opcodes() {
    let Some(img) = image() else { return };
    let mut m = disc::open_map(img, "maps/guardian.map").unwrap();
    let (mut shaders, mut nulls, mut sampler_misses) = (0usize, 0usize, 0usize);
    let mut by_kind = [0usize; 2];
    for code in ["pixl", "vtsh"] {
        for id in m.tags_of_group(fourcc(code)) {
            let name = m.tag_name(id).unwrap_or("?").to_owned();
            let (_, compiled) = m
                .compiled_shaders(id)
                .unwrap_or_else(|e| panic!("{code} {name}: {e}"));
            for (i, c) in compiled.into_iter().enumerate() {
                let Some(c) = c else {
                    nulls += 1;
                    continue;
                };
                let p = c
                    .program()
                    .unwrap_or_else(|e| panic!("{code} {name} [{i}]: {e}"));
                let unknown = p.unknowns();
                assert!(
                    unknown.is_empty(),
                    "{code} {name} [{i}]: {}",
                    unknown
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("; ")
                );
                assert!(!p.clauses.is_empty(), "{code} {name} [{i}]: no exec clause");
                // Every texture fetch constant should be a sampler the
                // constant table names (counted, not asserted: the register
                // to fetch-constant mapping is not verified).
                let samplers: Vec<u32> = c
                    .constants
                    .iter()
                    .filter(|k| k.register_set & 3 == 3)
                    .flat_map(|k| k.register_start..k.register_start + k.register_count.max(1))
                    .collect();
                sampler_misses += p
                    .texture_constants()
                    .iter()
                    .filter(|t| !samplers.contains(t))
                    .count();
                c.text(|s| m.string_id(s).map(str::to_owned)).unwrap();
                by_kind[(c.kind == ShaderKind::Vertex) as usize] += 1;
                shaders += 1;
            }
        }
    }
    eprintln!(
        "{shaders} shaders ({} pixel, {} vertex), {nulls} null, {sampler_misses} texture fetches on no named sampler",
        by_kind[0], by_kind[1]
    );
    assert!(by_kind[0] > 1500 && by_kind[1] > 50);
}

#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_census_of_guardians_four_material_families() {
    let Some(img) = image() else { return };
    let mut m = disc::open_map(img, "maps/guardian.map").unwrap();
    for family in FAMILIES {
        let c = material::census(&mut m, fourcc(family)).unwrap();
        eprintln!("{c}");
        assert!(c.materials > 0 && !c.sets.is_empty(), "{family}");
        assert_eq!(c.other_definitions, 0, "{family}");
        assert!(
            !c.categories.is_empty() && c.categories.iter().all(|k| !k.options.is_empty()),
            "{family}"
        );
        for k in &c.categories {
            assert_eq!(
                k.picks.iter().sum::<usize>(),
                c.materials,
                "{family} {}: every material picks one option",
                k.name
            );
        }
        for s in &c.sets {
            assert_eq!(
                s.other_templates,
                0,
                "{family} {}: one template a set",
                c.describe(s)
            );
            assert!(
                s.template.pixel_shader.is_some(),
                "{family} {}: a pixel shader",
                c.describe(s)
            );
            assert!(
                !s.template.entry_points.is_empty(),
                "{family} {}",
                c.describe(s)
            );
        }
    }
    let rmsh = material::census(&mut m, fourcc("rmsh")).unwrap();
    let names: Vec<&str> = rmsh.categories.iter().map(|k| k.name.as_str()).collect();
    for want in [
        "albedo",
        "bump_mapping",
        "alpha_test",
        "material_model",
        "environment_mapping",
        "self_illumination",
    ] {
        assert!(names.contains(&want), "rmsh category {want}: {names:?}");
    }
    // The level's own surfaces are mostly rmsh; the commonest set is on it.
    assert!(rmsh.level > 0 && rmsh.sets[0].level > 0);
    let eps: Vec<&str> = rmsh.sets[0]
        .template
        .entry_points
        .iter()
        .map(|e| e.0)
        .collect();
    for want in ["albedo", "static_per_pixel", "static_sh", "dynamic_light"] {
        assert!(
            eps.contains(&want),
            "the common rmsh set offers {want}: {eps:?}"
        );
    }
}

/// The most common `rmsh` option set's pixel shaders for `static_per_pixel`
/// and `static_sh`, and its `albedo` ones, as text. Written to
/// `$H3_UCODE_OUT` if it is set.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_common_rmsh_static_pixel_shaders_disassemble() {
    let Some(img) = image() else { return };
    let mut m = disc::open_map(img, "maps/guardian.map").unwrap();
    let c = material::census(&mut m, fourcc("rmsh")).unwrap();
    let set = &c.sets[0];
    let pixl = set.template.pixel_shader.unwrap();
    let (tag, compiled) = m.compiled_shaders(pixl).unwrap();
    let mut out = format!(
        "; rmsh option set [{}] ({} materials): {}\n",
        set.options
            .iter()
            .map(i16::to_string)
            .collect::<Vec<_>>()
            .join(" "),
        set.materials,
        c.describe(set)
    );
    for ep in ["static_per_pixel", "static_sh"] {
        let e = material::ENTRY_POINTS
            .iter()
            .position(|&n| n == ep)
            .unwrap();
        let range = shader::pixel_entry_point(&tag, e);
        assert_eq!(range.len(), 1, "{ep}: one compiled shader");
        for i in range {
            let s = compiled[i].as_ref().unwrap();
            out += &format!("\n; ===== entry point {ep}: compiled shader {i} =====\n");
            out += &s.text(|x| m.string_id(x).map(str::to_owned)).unwrap();
        }
    }
    // The albedo entry point: the spec of the standard family's albedo arm
    // (docs/tools/h3/materials.md, "The standard family").
    let albedo = material::ENTRY_POINTS.iter().position(|&n| n == "albedo").unwrap();
    let range = shader::pixel_entry_point(&tag, albedo);
    assert!(!range.is_empty(), "the common set has an albedo pixel shader");
    for i in range {
        let s = compiled[i].as_ref().unwrap();
        out += &format!("\n; ===== entry point albedo: compiled shader {i} =====\n");
        out += &s.text(|x| m.string_id(x).map(str::to_owned)).unwrap();
    }
    assert!(out.contains("tfetch2D") && out.contains("oC0"));
    if let Ok(path) = std::env::var("H3_UCODE_OUT") {
        std::fs::write(&path, &out).unwrap();
        eprintln!("wrote {path}");
    } else {
        eprintln!("{out}");
    }
}

/// The level option sets of `group` that `keep` takes, as text: each
/// set's pixel shaders of the entry points `eps` (every entry point with a
/// shader when empty).
fn level_sets_text<R: std::io::Read + std::io::Seek>(m: &mut crate::H3Map<R>, group: &str, eps: &[&str], keep: impl Fn(usize) -> bool) -> String {
    let c = material::census(m, fourcc(group)).unwrap();
    let mut out = String::new();
    for (n, set) in c.sets.iter().enumerate().filter(|(n, s)| s.level > 0 && keep(*n)) {
        let pixl = set.template.pixel_shader.unwrap();
        let (tag, compiled) = m.compiled_shaders(pixl).unwrap();
        out += &format!(
            "; ===== {group} option set {n} [{}] ({} materials, {} on the level): {}\n",
            set.options.iter().map(i16::to_string).collect::<Vec<_>>().join(" "),
            set.materials,
            set.level,
            c.describe(set)
        );
        for (e, ep) in material::ENTRY_POINTS.iter().enumerate() {
            if !eps.is_empty() && !eps.contains(ep) {
                continue;
            }
            for i in shader::pixel_entry_point(&tag, e) {
                let Some(s) = compiled[i].as_ref() else { continue };
                out += &format!("\n; ----- entry point {ep}: compiled shader {i} -----\n");
                out += &s.text(|x| m.string_id(x).map(str::to_owned)).unwrap();
            }
        }
        out += "\n";
    }
    out
}

fn write_or_print(var: &str, out: &str) {
    if let Ok(path) = std::env::var(var) {
        std::fs::write(&path, out).unwrap();
        eprintln!("wrote {path}");
    } else {
        eprintln!("{out}");
    }
}

/// Every level `rmtr` option set's `albedo` and `static_per_pixel` pixel
/// shaders as text: the terrain family's spec (docs/tools/h3/materials.md,
/// "The terrain family"). Written to `$H3_RMTR_UCODE_OUT` if it is set.
/// The map is `$H3_UCODE_MAP` (a stem, default `guardian`; `riverworld`
/// has the four-material sets).
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_level_rmtr_pixel_shaders_disassemble() {
    let Some(img) = image() else { return };
    let stem = std::env::var("H3_UCODE_MAP").unwrap_or_else(|_| "guardian".into());
    let mut m = disc::open_map(img, &format!("maps/{stem}.map")).unwrap();
    let out = level_sets_text(&mut m, "rmtr", &["albedo", "static_per_pixel"], |_| true);
    assert!(out.contains("tfetch2D") && out.contains("entry point albedo"), "the level's terrain has an albedo shader");
    write_or_print("H3_RMTR_UCODE_OUT", &out);
}

/// Every level `rmsh` option set but the commonest (its own dump,
/// `disc_the_common_rmsh_static_pixel_shaders_disassemble`), its `albedo`
/// and `static_per_pixel` pixel shaders, then every level `rmhg` option
/// set's shaders of every entry point: the spec of the option variants
/// (self-illumination, albedo variants, alpha test, blend modes) and the
/// halogram (docs/tools/h3/materials.md, "What the ports need"). Written
/// to `$H3_VARIANTS_UCODE_OUT` if it is set.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_level_rmsh_variants_and_rmhg_pixel_shaders_disassemble() {
    let Some(img) = image() else { return };
    let mut m = disc::open_map(img, "maps/guardian.map").unwrap();
    let mut out = level_sets_text(&mut m, "rmsh", &["albedo", "static_per_pixel"], |n| n > 0);
    assert!(out.contains("self_illum"), "the level's self-illuminated sets are dumped");
    out += &level_sets_text(&mut m, "rmhg", &[], |_| true);
    assert!(out.contains("===== rmhg"), "the level's halogram is dumped");
    write_or_print("H3_VARIANTS_UCODE_OUT", &out);
}

/// The postprocess shaders between the materials and the screen, as
/// text: final_composite (the tone curve), its depth-of-field variant
/// (the `ldr_gamma2` square), the bloom downsamples, `add`,
/// `bloom_add_alpha1`, `gamma_correct` and `exposure_downsample`
/// (docs/tools/h3/notes/2026-12-06-composite-evidence.md). Written to
/// `$H3_POSTPROCESS_UCODE_OUT` if it is set.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_postprocess_pixel_shaders_disassemble() {
    let Some(img) = image() else { return };
    let mut m = disc::open_map(img, "maps/guardian.map").unwrap();
    let mut out = String::new();
    let mut text_of = |name: &str| -> String {
        let id = m
            .find_tag(&format!("rasterizer\\shaders\\{name}"), fourcc("pixl"))
            .unwrap_or_else(|| panic!("{name}"));
        let (_, compiled) = m.compiled_shaders(id).unwrap();
        assert_eq!(compiled.len(), 1, "{name}: one compiled shader");
        let t = compiled[0].as_ref().unwrap().text(|x| m.string_id(x).map(str::to_owned)).unwrap();
        out += &format!("; ===== pixl rasterizer\\shaders\\{name}\n{t}\n");
        t
    };
    let fc = text_of("final_composite");
    for want in [
        "tone_curve_constants",
        "p_postprocess_hue_saturation_matrix",
        "p_postprocess_contrast",
        "surface_sampler",
        "bloom_sampler",
        // surface * bloom.a + bloom, then min(x, c3.x) and the cubic.
        "mad r1.xyz_, r1.xyzz, r0.wwww, r0.xyzz",
        "min r0.xyz_, r0.xyzz, c3.xxxx",
        "mad r1.xyz_, r0.xyzz, c3.wwww, c3.zzzz",
        "mad r1.xyz_, r1.xyzz, r0.xyzz, c3.yyyy",
        "mul oC0.xyz1, r1.yzxx, r0.yzxx",
    ] {
        assert!(fc.contains(want), "final_composite: {want}");
    }
    assert!(!fc.contains("ldr_gamma2"), "the plain composite reads the LDR target as fetched");
    let dof = text_of("final_composite_dof");
    assert!(
        dof.contains("ldr_gamma2") && dof.contains("mul r1.xyz_, r1.xyzz, r1.xyzz"),
        "the dof variant squares the LDR target under ldr_gamma2"
    );
    for name in [
        "downsample_4x4_block_bloom",
        "downsample_4x4_block_bloom_ldr",
        "add",
        "bloom_add_alpha1",
        "gamma_correct",
        "exposure_downsample",
    ] {
        text_of(name);
    }
    assert!(out.contains("gamma_power") && out.contains("intensity_vector"));
    write_or_print("H3_POSTPROCESS_UCODE_OUT", &out);
}

/// `rasterizer_globals`' explicit shaders by index (the block of
/// `(vtsh, pixl)` references at `rasg + 0x38`, 0x20 bytes each, that
/// default.xex binds by index through 0x8216d438), and the pixel
/// shaders of the camera's luminance measure as text: every
/// `rasterizer\shaders\` pixel shader named for exposure or luminance
/// (docs/tools/h3/notes/2026-12-06-auto-exposure-evidence.md). Written
/// to `$H3_EXPLICIT_SHADERS_OUT` if it is set.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_the_explicit_shaders_are_named_by_index() {
    let Some(img) = image() else { return };
    let mut m = disc::open_map(img, "maps/guardian.map").unwrap();
    let rasg = m.singleton(fourcc("rasg")).unwrap();
    let bytes = m.read_tag(rasg).unwrap();
    let be = |b: &[u8], at: usize| u32::from_be_bytes(b[at..at + 4].try_into().unwrap());
    let (count, addr) = (be(&bytes, 0x38) as usize, be(&bytes, 0x3c));
    assert!(count > 0x4b, "the explicit block reaches final_composite_debug");
    let block = m.read_tag_addr(addr, count * 0x20).unwrap();
    let name = |m: &crate::map::H3Map<_>, at: usize| {
        let id = crate::TagId(be(&block, at));
        if id.is_none() { "-".to_owned() } else { m.tag_name(id).unwrap_or("?").to_owned() }
    };
    let mut out = String::new();
    let mut names = Vec::new();
    for i in 0..count {
        let (v, p) = (name(&m, i * 0x20 + 0xc), name(&m, i * 0x20 + 0x1c));
        out += &format!("{i:#04x} {v} {p}\n");
        names.push(p);
    }
    assert_eq!(names[0x12], "rasterizer\\shaders\\final_composite");
    let measure: Vec<String> = m
        .tags_of_group(fourcc("pixl"))
        .into_iter()
        .filter_map(|id| m.tag_name(id).map(str::to_owned))
        .filter(|n| n.starts_with("rasterizer\\shaders\\") && (n.contains("exposure") || n.contains("lumin")))
        .collect();
    assert!(measure.iter().any(|n| n.ends_with("\\exposure_downsample")));
    for n in &measure {
        let id = m.find_tag(n, fourcc("pixl")).unwrap();
        let (_, compiled) = m.compiled_shaders(id).unwrap();
        for c in compiled.iter().flatten() {
            let t = c.text(|x| m.string_id(x).map(str::to_owned)).unwrap();
            out += &format!("; ===== pixl {n}\n{t}\n");
        }
    }
    write_or_print("H3_EXPLICIT_SHADERS_OUT", &out);
}
