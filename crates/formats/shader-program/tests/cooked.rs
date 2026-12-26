//! The form an editor saves and a renderer reads.

use shader_program::{
    Cooked, Cover, FORMAT, Look, MAX_FUNCTIONS, MAX_TEXTURES, MAX_VALUES, ObjectBlock, Picture,
    Program, sampler_binding, texture_binding,
};

fn cooked() -> Cooked {
    Cooked {
        format: FORMAT,
        name: "Test".into(),
        program: Program {
            look: Look {
                cover: Cover::Add,
                two_sided: true,
            },
            wgsl: "fn a() {}".into(),
            pictures: vec![Picture {
                path: "test/base".into(),
                repeat: true,
            }],
            functions: vec!["primary_ammunition".into()],
        },
        values: vec![[1.0, 2.0, 3.0, 4.0]],
        glows: true,
    }
}

#[test]
fn a_shader_reads_back_from_json() {
    let shader = cooked();
    let text = serde_json::to_string(&shader).expect("json");
    assert_eq!(
        serde_json::from_str::<Cooked>(&text).expect("a shader"),
        shader
    );
    assert_eq!(shader.problem(), None);
}

#[test]
fn the_host_goes_ahead_of_the_program() {
    assert_eq!(cooked().program.module("// host"), "// host\nfn a() {}");
}

#[test]
fn a_shader_past_what_the_bindings_hold_says_so() {
    let mut s = cooked();
    s.values = vec![[0.0; 4]; MAX_VALUES + 1];
    assert_eq!(
        s.problem().as_deref(),
        Some("this shader has 129 values, and a shader has at most 128")
    );
    let mut s = cooked();
    s.program.pictures = vec![s.program.pictures[0].clone(); MAX_TEXTURES + 1];
    assert_eq!(
        s.problem().as_deref(),
        Some("this shader has 9 pictures, and a shader has at most 8")
    );
    let mut s = cooked();
    s.program.functions = vec![String::new(); MAX_FUNCTIONS + 1];
    assert!(s.problem().is_some());
    let mut s = cooked();
    s.format = 2;
    assert_eq!(
        s.problem().as_deref(),
        Some("this shader is saved in form 2, and this build reads form 1")
    );
}

#[test]
fn the_buffers_are_always_the_same_size() {
    let bytes = cooked().material_bytes();
    assert_eq!(bytes.len(), 2048);
    assert_eq!(bytes[4..8], 2.0f32.to_le_bytes());
    assert!(bytes[16..].iter().all(|b| *b == 0));
    assert_eq!(ObjectBlock::default().to_bytes().len(), ObjectBlock::SIZE);
}

#[test]
fn the_samplers_follow_the_pictures() {
    assert_eq!(
        (texture_binding(0), texture_binding(MAX_TEXTURES - 1)),
        (1, 8)
    );
    assert_eq!(
        (sampler_binding(0), sampler_binding(MAX_TEXTURES - 1)),
        (9, 16)
    );
}
