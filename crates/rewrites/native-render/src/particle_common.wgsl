// Particle records, shared by the update kernels and the draw.
// native_render::particle_system mirrors every struct byte for byte
// (docs/rewrites/native-render/objects/native-particles.md, "GPU particle systems").

struct Property {
    input: u32,
    range: u32,
    modifier_input: u32,
    modifier: u32,
    lo: f32,
    hi: f32,
    map: u32,
    _pad: u32,
    curve_lo: array<vec4<f32>, 4>,
    curve_hi: array<vec4<f32>, 4>,
}

struct ColourProperty {
    input: u32,
    range: u32,
    modifier_input: u32,
    modifier: u32,
    curve_lo: array<vec4<f32>, 4>,
    curve_hi: array<vec4<f32>, 4>,
    gradient: array<vec4<f32>, 8>,
}

struct Sprite {
    window: vec4<f32>,
    registration: vec2<f32>,
    _pad: vec2<f32>,
}

// The draw's per-system values (particle_system.rs `Look`).
struct Look {
    orientation: u32,
    edge_fade: f32,
    tint_mix: f32,
    _pad: f32,
    // The distortion pass's BUMPENVMAT 00, 01, 10, 11.
    bump: vec4<f32>,
}

// The held guest inputs (particle_system.rs `Held`): each lane a
// Spawn::guest slot, 0xffffffff for none.
struct Held {
    lanes: vec4<u32>,
    bounded: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

struct Definition {
    flags: u32,
    sequence_first: i32,
    sequence_pick: u32,
    frames: u32,
    sequences: u32,
    angle_scale: f32,
    spin: f32,
    size_scale: f32,
    tint: vec4<f32>,
    gravity: vec3<f32>,
    drag: f32,
    fixed_window: vec4<f32>,
    fixed_corners: vec4<f32>,
    rotation: Property,
    alpha: Property,
    size: Property,
    frame: Property,
    colour: ColourProperty,
    look: Look,
    held: Held,
}

struct Particle {
    position: vec3<f32>,
    age: f32,
    velocity: vec3<f32>,
    lifetime: f32,
    random: vec4<f32>,
    id: u32,
    words: u32,
    tint: u32,
    colour: u32,
    size: f32,
    rotation: f32,
    blend: f32,
    spin: f32,
    window: vec4<f32>,
    next_window: vec4<f32>,
    corners: vec4<f32>,
    spin_rate: f32,
    // The callback's axis (particle_system.rs `Particle::axis`): three
    // scalars, a vec3 would align to 16.
    axis_x: f32,
    axis_y: f32,
    axis_z: f32,
    // The definition's held guest inputs.
    held: vec4<f32>,
}

struct Spawn {
    position: vec3<f32>,
    lifetime: f32,
    velocity: vec3<f32>,
    id: u32,
    random: vec4<f32>,
    words: u32,
    tint: u32,
    age: f32,
    spin: f32,
    spin_rate: f32,
    axis_x: f32,
    axis_y: f32,
    axis_z: f32,
    // The guest's inputs 4 to 10, 12 and 13 (particle_system.rs
    // HELD_INPUTS), padded to 12.
    guest: array<f32, 12>,
}

