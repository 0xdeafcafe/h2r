//! The metadata overlay over a synthetic map: invented groups, names and
//! bytes, built by `map::build`. No game data.

use std::io::Cursor;

use map::build::{BspField, Block, FixupKind, TagPayload, TagSet};
use map::{CacheType, FourCC, Map, TagId};

use super::*;
use native_render::hot_params::{declare_atmosphere_params, declare_lightmap_params, declare_sun_params};

struct Tiny {
    bytes: Vec<u8>,
    thing: TagId,
    bsp: TagId,
}

/// A map with globals, a scenario, a structure BSP in its own region and
/// a tag of an invented group in the ordinary metadata.
fn tiny() -> Tiny {
    let cc = |s: &[u8; 4]| FourCC(*s);
    let mut set = TagSet::new(CacheType::Multiplayer, "tiny", "invented\\scenarios\\tiny");
    for g in [b"matg", b"scnr", b"sbsp", b"thng"] {
        set.add_group(cc(g), None, None);
    }
    set.strings = vec![Some(String::new())];
    let globals = set
        .add_tag(cc(b"matg"), "globals\\globals", TagPayload::Built(Block::zeroed(0x40)))
        .unwrap();
    let scenario = set.add_tag(cc(b"scnr"), "invented\\scenarios\\tiny", TagPayload::Empty).unwrap();
    let bsp = set
        .add_tag(cc(b"sbsp"), "invented\\bsp", TagPayload::Built(Block::new((0u8..0x40).collect())))
        .unwrap();
    let thing = set
        .add_tag(cc(b"thng"), "invented\\thing", TagPayload::Built(Block::new(vec![0x11; 0x30])))
        .unwrap();
    let section = set.add_bsp(bsp, None);
    let mut descriptor = Block::zeroed(0x44);
    for (at, field) in [(0, BspField::FileOffset), (4, BspField::Size), (8, BspField::Address)] {
        descriptor.fixup(at, FixupKind::Bsp { section, field });
    }
    descriptor.tag_id(0x14, bsp).tag_id(0x1c, TagId::NULL);
    let mut scen = Block::zeroed(0x3e0);
    scen.block(0x210, 1, descriptor);
    set.tag_mut(scenario).unwrap().payload = TagPayload::Built(scen);
    set.scenario = scenario;
    set.globals = globals;
    let (bytes, _) = set.build().unwrap();
    Tiny { bytes, thing, bsp }
}

/// The map as a live open reads it: through `o`.
fn open(bytes: &[u8], o: &vfs::RawOverlay) -> Map<vfs::OverlaidReader<Cursor<Vec<u8>>>> {
    let reader = vfs::OverlaidReader::new(Cursor::new(bytes.to_vec()), o.clone(), "tiny", 0).unwrap();
    Map::from_reader(reader).unwrap()
}

fn address(map: &Map<impl Read + Seek>, tag: TagId) -> (u32, u64) {
    let loc = map.tag(tag).unwrap().location.unwrap();
    (loc.address, loc.file_offset().unwrap())
}

#[test]
fn a_map_opened_after_a_write_reads_it_and_a_revert_restores_the_files() {
    let t = tiny();
    let file = Map::from_reader(Cursor::new(t.bytes.clone())).unwrap();
    let spaces = Spaces::of(&file);
    let (at, _) = address(&file, t.thing);
    let o = vfs::RawOverlay::new();
    // Guest memory holds the write; the notice's span is copied out.
    assert_eq!(overlay_metadata(&o, "tiny", &spaces, t.thing.0, &[(at + 4, vec![9, 9, 9, 9])]), 1);
    assert!(!o.holds_raw(), "a metadata copy refuses no snapshot");
    let mut edited = open(&t.bytes, &o);
    let bytes = edited.read_tag_bytes(t.thing).unwrap();
    assert_eq!(&bytes[..10], &[0x11, 0x11, 0x11, 0x11, 9, 9, 9, 9, 0x11, 0x11]);
    // A revert: guest memory holds the old bytes again.
    overlay_metadata(&o, "tiny", &spaces, t.thing.0, &[(at + 4, vec![0x11; 4])]);
    assert_eq!(open(&t.bytes, &o).read_tag_bytes(t.thing).unwrap(), vec![0x11; 0x30]);
    // Another salt of the same slot is the same tag, as the native maps match.
    let other_salt = (t.thing.0 & 0xffff) | 0x1234_0000;
    assert_eq!(overlay_metadata(&o, "tiny", &spaces, other_salt, &[(at, vec![7])]), 1);
}

#[test]
fn a_bsp_region_write_lands_at_that_regions_offset() {
    let t = tiny();
    let file = Map::from_reader(Cursor::new(t.bytes.clone())).unwrap();
    let spaces = Spaces::of(&file);
    let (at, offset) = address(&file, t.bsp);
    assert_ne!(
        file.tag(t.bsp).unwrap().location.unwrap().space,
        file.metadata_space().unwrap(),
        "the BSP has its own region"
    );
    assert_eq!(spaces.offset(t.bsp.0, at + 8, 2), Some(offset + 8));
    let o = vfs::RawOverlay::new();
    overlay_metadata(&o, "tiny", &spaces, t.bsp.0, &[(at + 8, vec![0xee, 0xef])]);
    assert_eq!(o.summary().metadata_bytes, 2);
    let bytes = open(&t.bytes, &o).read_tag_bytes(t.bsp).unwrap();
    let mut want: Vec<u8> = (0u8..0x40).collect();
    want[8] = 0xee;
    want[9] = 0xef;
    assert_eq!(bytes, want);
}

#[test]
fn a_span_outside_its_tags_region_is_left_out() {
    let t = tiny();
    let file = Map::from_reader(Cursor::new(t.bytes.clone())).unwrap();
    let spaces = Spaces::of(&file);
    let o = vfs::RawOverlay::new();
    // An address in the edit arena: no file holds it.
    let arena = hot_tags::arena::WINDOW.start;
    assert_eq!(overlay_metadata(&o, "tiny", &spaces, t.thing.0, &[(arena, vec![1, 2])]), 0);
    assert!(o.is_empty());
}

#[test]
fn a_jmad_move_and_revert_flush_shared_and_arena_clip_keys() {
    use runtime::guest::Permissions;

    const GRAPH: u32 = 0x1000_0000;
    const SHARED: u32 = GRAPH + 0x2000;
    const ARENA: u32 = hot_tags::arena::WINDOW.start;
    const STRIDE: u32 = tags::anim::ANIMATION_SIZE as u32;
    const SIZES: u32 = 0x3c;
    let mut g = runtime::Guest::new();
    g.map_zeroed(GRAPH, 0x4000, Permissions::RW).unwrap();
    g.map_zeroed(ARENA, 0x1000, Permissions::RW).unwrap();

    let root = GRAPH + ANIMATION_BLOCK;
    let mut notice = hot_tags::TagWrite {
        group: FourCC(*b"jmad"),
        tag: 0x19,
        address: GRAPH,
        size: tags::anim::HEADER_SIZE as u32,
        range: root..root + 8,
        spans: Vec::new(),
        moved_blocks: Vec::new(),
        revert: false,
    };
    g.set_u32(root, 2).unwrap();
    g.set_u32(root + 4, SHARED).unwrap();

    let graph_range = SHARED..SHARED + 2 * STRIDE;
    let arena_range = ARENA..ARENA + 3 * STRIDE;
    assert_eq!(animation_clip_ranges(&g, &notice), std::slice::from_ref(&graph_range));

    g.set_u32(root, 3).unwrap();
    g.set_u32(root + 4, ARENA).unwrap();
    notice.moved_blocks = vec![hot_tags::BlockRepoint {
        root,
        previous: (2, SHARED),
    }];
    assert_eq!(
        animation_clip_ranges(&g, &notice),
        [arena_range.clone(), graph_range.clone()]
    );

    g.set_u32(root, 2).unwrap();
    g.set_u32(root + 4, SHARED).unwrap();
    notice.revert = true;
    notice.moved_blocks[0].previous = (3, ARENA);
    let ranges = animation_clip_ranges(&g, &notice);
    assert_eq!(ranges, [graph_range, arena_range]);
    let unaffected = SHARED + 2 * STRIDE + SIZES;
    let touched = |key| ranges.iter().any(|r| r.contains(&key));
    assert!(touched(SHARED + SIZES));
    assert!(touched(ARENA + 2 * STRIDE + SIZES));
    assert!(!touched(unaffected), "the next graph's clip stays cached");
}

#[test]
fn a_corrupt_jmad_block_pair_cannot_flush_an_unrelated_range() {
    use runtime::guest::Permissions;

    const GRAPH: u32 = 0x1000_0000;
    let mut g = runtime::Guest::new();
    g.map_zeroed(GRAPH, 0x2000, Permissions::RW).unwrap();
    let root = GRAPH + ANIMATION_BLOCK;
    let notice = hot_tags::TagWrite {
        group: FourCC(*b"jmad"),
        tag: 0x19,
        address: GRAPH,
        size: tags::anim::HEADER_SIZE as u32,
        range: root..root + 8,
        spans: std::iter::once(root..root + 8).collect(),
        moved_blocks: Vec::new(),
        revert: false,
    };

    g.set_u32(root, u32::MAX).unwrap();
    g.set_u32(root + 4, GRAPH + 0x1000).unwrap();
    assert!(animation_clip_ranges(&g, &notice).is_empty());
    g.set_u32(root, 1).unwrap();
    g.set_u32(root + 4, GRAPH + 0x3000).unwrap();
    assert!(animation_clip_ranges(&g, &notice).is_empty());
}

/// Every native pass is a `render.toggle` (`pass.*`), on at start, and
/// setting one switches the pass the frame graph reads.
#[cfg(feature = "gpu")]
#[test]
fn every_native_pass_is_a_render_toggle_that_switches_it() {
    use native_render::passes::{self, Pass};
    let hub = hot_render::Hub::new();
    declare_pass_toggles(&hub);
    let toggles = hub.toggles();
    for pass in Pass::ALL {
        let t = toggles.iter().find(|t| t.name == pass.toggle()).unwrap_or_else(|| panic!("{pass:?} has no toggle"));
        assert!(t.on && t.default, "{pass:?} starts on");
        assert_eq!(t.about, pass.about());
    }
    hub.set_toggle(Pass::Decorators.toggle(), Some(false)).unwrap();
    assert!(!passes::drawn(Pass::Decorators));
    assert!(passes::drawn(Pass::Objects));
    hub.set_toggle(Pass::Decorators.toggle(), None).unwrap();
    assert!(passes::drawn(Pass::Decorators), "reset turns it back on");
}

/// `structure.layer<N>` and `structure.cluster<C>.part<P>` are
/// `render.toggle`s: the layers listed, the parts made on first use, each
/// hiding what the stages read, and a name that is neither refused.
#[cfg(feature = "gpu")]
#[test]
fn structure_layers_and_parts_are_render_toggles_that_hide_them() {
    use native_render::structure_toggles as structure;
    use native_render::world::Owner;
    let hub = hot_render::Hub::new();
    declare_structure_toggles(&hub);
    let listed: Vec<String> = hub.toggles().into_iter().map(|t| t.name).collect();
    for layer in STRUCTURE_LAYERS {
        assert!(listed.contains(&format!("structure.layer{layer}")), "{layer}: {listed:?}");
    }
    assert!(hub.toggles().iter().all(|t| t.on), "everything draws at start");

    let part = Owner::Cluster(7001);
    hub.set_toggle("structure.layer20", Some(false)).unwrap();
    assert!(!structure::drawn(20, part, 0) && structure::drawn(15, part, 0));
    hub.set_toggle("structure.layer20", None).unwrap();
    assert!(structure::drawn(20, part, 0));

    let made = hub.set_toggle("structure.cluster7001.part2", Some(false)).unwrap();
    assert!(!made.on && made.default);
    assert!(!structure::drawn(15, part, 2) && structure::drawn(15, part, 1));
    assert!(hub.toggles().iter().any(|t| t.name == "structure.cluster7001.part2" && !t.on));
    hub.set_toggle("structure.cluster7001.part2", None).unwrap();
    assert!(structure::drawn(15, part, 2));

    assert!(hub.set_toggle("structure.layer40", Some(false)).unwrap_err().contains("not below 32"));
    assert!(hub.set_toggle("structure.nonsense", Some(false)).is_err());
}

/// `light.layer12`, `light.layer13` and `light.skip<N>` are `render.toggle`s
/// that switch what a light run records.
#[cfg(feature = "gpu")]
#[test]
fn light_layers_and_lights_are_render_toggles() {
    use native_render::light_toggles as lights;
    let hub = hot_render::Hub::new();
    declare_light_toggles(&hub);
    let listed: Vec<String> = hub.toggles().into_iter().map(|t| t.name).collect();
    assert!(listed.contains(&"light.layer12".into()) && listed.contains(&"light.layer13".into()), "{listed:?}");
    hub.set_toggle("light.layer13", Some(false)).unwrap();
    assert!(lights::layer_drawn(12) && !lights::layer_drawn(13));
    hub.set_toggle("light.layer13", None).unwrap();
    assert!(lights::layer_drawn(13));
    let (n, _) = lights::ordinal([0xdead, 0xbeef, 0xf00d]);
    hub.set_toggle(&format!("light.skip{n}"), Some(false)).unwrap();
    assert!(!lights::light_drawn(n));
    hub.set_toggle(&format!("light.skip{n}"), None).unwrap();
    assert!(lights::light_drawn(n));
    assert!(hub.set_toggle("light.skipper", Some(false)).is_err());
}

/// `lightmap.view` is a `render.param` that starts at 0 (the arm's light).
#[cfg(feature = "gpu")]
#[test]
fn lightmap_view_is_a_render_param_defaulting_to_zero() {
    let hub = hot_render::Hub::new();
    declare_lightmap_params(&hub);
    let info = hub.params().into_iter().find(|p| p.name == "lightmap.view").expect("declared");
    assert_eq!(info.default, 0.0);
    hub.set_param("lightmap.view", Some(2.0)).unwrap();
    assert_eq!(native_render::options::lightmap_view(), 2.0);
    hub.set_param("lightmap.view", Some(9.0)).unwrap();
    assert_eq!(native_render::options::lightmap_view(), 0.0, "out of range is the light");
    hub.set_param("lightmap.view", None).unwrap();
    assert_eq!(native_render::options::lightmap_view(), 0.0);
}

/// `gi.bounce` (on) and `gi.bounce.view` (drawn) are `render.param`s that
/// pick what the live sun's bounce writes.
#[cfg(feature = "gpu")]
#[test]
fn the_live_bounce_params_pick_its_mode() {
    use level_packs::live_bounce::Mode;
    use native_render::live_bounce::mode;
    let hub = hot_render::Hub::new();
    declare_lightmap_params(&hub);
    let default = |name: &str| hub.params().into_iter().find(|p| p.name == name).expect("declared").default;
    assert_eq!((default("gi.bounce"), default("gi.bounce.view")), (1.0, 0.0));
    hub.set_param("gi.bounce.view", Some(1.0)).unwrap();
    assert_eq!(mode(), Mode::Alone);
    hub.set_param("gi.bounce", Some(0.0)).unwrap();
    assert_eq!(mode(), Mode::Off);
    hub.set_param("gi.bounce", None).unwrap();
    hub.set_param("gi.bounce.view", None).unwrap();
    assert_eq!(mode(), Mode::Drawn);
}

/// `glow.lights` (on) and `glow.lights.scale` (1) are `render.param`s that
/// switch and scale the glowing objects' lights
/// (docs/engine/native-render/lighting/glow-lights.md).
#[cfg(feature = "gpu")]
#[test]
fn the_glow_light_params_switch_and_scale_them() {
    use native_render::glow_lights::{enabled, scale};
    let hub = hot_render::Hub::new();
    declare_lightmap_params(&hub);
    let default = |name: &str| hub.params().into_iter().find(|p| p.name == name).expect("declared").default;
    assert_eq!((default("glow.lights"), default("glow.lights.scale")), (1.0, 2.0));
    hub.set_param("glow.lights", Some(0.0)).unwrap();
    assert!(!enabled());
    hub.set_param("glow.lights.scale", Some(3.0)).unwrap();
    assert_eq!(scale(), 3.0);
    hub.set_param("glow.lights", None).unwrap();
    hub.set_param("glow.lights.scale", None).unwrap();
    assert!(enabled());
    assert_eq!(scale(), 2.0);
}

#[test]
fn the_emitted_light_and_spot_params_switch_them() {
    use native_render::glow_lights::{emitted_enabled, spot_enabled};
    let hub = hot_render::Hub::new();
    declare_lightmap_params(&hub);
    let default = |name: &str| hub.params().into_iter().find(|p| p.name == name).expect("declared").default;
    assert_eq!((default("emitted.lights"), default("flashlight.spot")), (1.0, 1.0));
    hub.set_param("emitted.lights", Some(0.0)).unwrap();
    hub.set_param("flashlight.spot", Some(0.0)).unwrap();
    assert!(!emitted_enabled() && !spot_enabled());
    hub.set_param("emitted.lights", None).unwrap();
    hub.set_param("flashlight.spot", None).unwrap();
    assert!(emitted_enabled() && spot_enabled());
}

/// Bright Dynamic's dials (dynamic-live-gi.md, "Dials") are `render.param`s
/// at the defaults the solve's `Knobs` start from, there is no `gi.live`
/// (Dynamic draws no baked ambient whatever a param says), and a set dial
/// reaches the solve.
#[cfg(feature = "gpu")]
#[test]
fn the_bright_dynamic_dials_are_params_at_the_knobs_defaults() {
    use level_packs::live_bounce::Knobs;
    use native_render::live_bounce::knobs;
    let hub = hot_render::Hub::new();
    declare_lightmap_params(&hub);
    let default = |name: &str| hub.params().into_iter().find(|p| p.name == name).expect("declared").default;
    let k = Knobs::default();
    assert!(hub.params().iter().all(|p| p.name != "gi.live"), "no param puts a baked ambient under Dynamic");
    assert_eq!([default("gi.sky"), default("gi.lamps"), default("gi.glow"), default("gi.fill")], [k.sky, k.lamps, k.glow, k.fill]);
    assert_eq!([default("gi.floor"), default("gi.bounce.gain"), default("gi.bounces")], [k.floor, k.gain, k.bounces as f32]);
    assert_eq!([default("gi.exposure"), default("gi.exposure.auto"), default("gi.shoulder"), default("gi.view")], [1.0, 1.0, 0.8, 0.0]);
    assert_eq!(default("gi.water"), k.water);
    // The mode under Dynamic is `native_render::live_bounce`'s
    // own test: the Lighting value is a global the test above reads too.
    hub.set_param("gi.sky", Some(2.5)).unwrap();
    assert_eq!(knobs().sky, 2.5);
    hub.set_param("gi.sky", None).unwrap();
    assert_eq!(knobs(), k);
}

/// The volumetrics dials (dynamic-live-gi.md, "Dials") are `render.param`s
/// at `volumes::Dials`'s defaults, and a set dial reaches the grid.
#[cfg(feature = "gpu")]
#[test]
fn the_volume_dials_are_params_at_the_grid_defaults() {
    use native_render::volumes::{Dials, dials};
    let hub = hot_render::Hub::new();
    declare_lightmap_params(&hub);
    let default = |name: &str| hub.params().into_iter().find(|p| p.name == name).expect("declared").default;
    let d = Dials::default();
    assert_eq!(default("vol.on"), if d.on { 1.0 } else { 0.0 });
    assert_eq!(default("vol.vr"), if d.vr { 1.0 } else { 0.0 });
    assert_eq!(
        [
            default("vol.density"),
            default("vol.g"),
            default("vol.sun"),
            default("vol.lamps"),
            default("vol.sky"),
            default("vol.history"),
            default("vol.height"),
            default("vol.planar"),
        ],
        [d.density, d.g, d.sun, d.lamps, d.sky, d.history, d.height, d.planar]
    );
    assert_eq!(default("gi.attached"), 1.0);
    // The no-bake path's dials (dynamic-live-gi.md, "No bake").
    assert_eq!([default("nobake.sun"), default("nobake.sky")], [native_render::nobake::SUN_STRENGTH, native_render::nobake::SKY_GAIN]);
    hub.set_param("vol.g", Some(0.3)).unwrap();
    assert_eq!(dials().g, 0.3);
    hub.set_param("vol.g", None).unwrap();
    assert_eq!(dials(), d);
}

/// The atmosphere's dials (dynamic-live-gi.md, "Dials") are `render.param`s
/// at NaN, the map's `sky-light` item; a set value goes over the item and a
/// reset gives it back.
#[cfg(feature = "gpu")]
#[test]
fn the_atmosphere_dials_go_over_the_maps_item() {
    use native_render::atmosphere::{FIELDS, Look, in_force};
    let hub = hot_render::Hub::new();
    declare_atmosphere_params(&hub);
    for &(param, ..) in FIELDS {
        let info = hub.params().into_iter().find(|p| p.name == param).expect("declared");
        assert!(info.default.is_nan(), "{param}");
    }
    hub.set_param("sky.authored", Some(0.9)).unwrap();
    assert_eq!(in_force().authored, 0.9);
    hub.set_param("sky.authored", None).unwrap();
    assert_eq!(in_force().authored, Look::default().authored);
}

/// `particle.sun` and `particle.shadow` are `render.param`s at
/// `native_render::particle_light`'s defaults, and a set reaches the dial.
#[cfg(feature = "gpu")]
#[test]
fn the_particle_sun_params_reach_the_dials() {
    use native_render::particle_light::{SHADOW_DEFAULT, SUN_DEFAULT, shadow, sun};
    let hub = hot_render::Hub::new();
    declare_lightmap_params(&hub);
    let default = |name: &str| hub.params().into_iter().find(|p| p.name == name).expect("declared").default;
    assert_eq!([default("particle.sun"), default("particle.shadow")], [SUN_DEFAULT, SHADOW_DEFAULT]);
    hub.set_param("particle.shadow", Some(2.0)).unwrap();
    assert_eq!(shadow(), 2.0);
    hub.set_param("particle.shadow", None).unwrap();
    assert_eq!((sun(), shadow()), (SUN_DEFAULT, SHADOW_DEFAULT));
}

/// The `*.source` params are `render.param`s that start at 0, the
/// Lighting row's knob; a set forces its knob into the frame's options.
#[cfg(feature = "gpu")]
#[test]
fn the_knob_source_params_force_over_the_lighting_row() {
    use native_render::options::{Lightmaps, RenderOptions};
    let hub = hot_render::Hub::new();
    declare_lightmap_params(&hub);
    for name in ["lightmap.source", "shadows.source", "ao.source"] {
        let info = hub.params().into_iter().find(|p| p.name == name).expect("declared");
        assert_eq!(info.default, 0.0, "{name}");
    }
    let row = RenderOptions::default();
    hub.set_param("lightmap.source", Some(2.0)).unwrap();
    assert_eq!(row.with_forced_knobs().lightmaps, Lightmaps::Rebaked);
    hub.set_param("lightmap.source", None).unwrap();
    assert_eq!(row.with_forced_knobs(), row, "reset follows the row");
}

/// `lightmap.scale` is a `render.param` that starts at 1 and writes the
/// multiplier the frame blocks carry.
#[cfg(feature = "gpu")]
#[test]
fn lightmap_scale_is_a_render_param_defaulting_to_one() {
    let hub = hot_render::Hub::new();
    declare_lightmap_params(&hub);
    let info = hub.params().into_iter().find(|p| p.name == "lightmap.scale").expect("declared");
    assert_eq!(info.default, 1.0);
    assert_eq!(native_render::options::lightmap_scale(), 1.0);
    hub.set_param("lightmap.scale", Some(0.5)).unwrap();
    assert_eq!(native_render::options::lightmap_scale(), 0.5);
    hub.set_param("lightmap.scale", None).unwrap();
    assert_eq!(native_render::options::lightmap_scale(), 1.0, "reset gives retail's page back");
}

/// The day cycle's params (dynamic-live-gi.md, "Day and night"): a time
/// of day reaches the live sun, the moon's and the night's dials reach
/// `day_cycle`, and a set back to the default puts the tag's sun back.
#[cfg(feature = "gpu")]
#[test]
fn the_day_cycle_params_reach_the_sun_and_the_night() {
    use native_render::{day_cycle, sun_live};
    let hub = hot_render::Hub::new();
    declare_sun_params(&hub);
    let default = |name: &str| hub.params().into_iter().find(|p| p.name == name).expect("declared").default;
    assert!(default("sun.time").is_nan());
    assert_eq!([default("sun.time.speed"), default("moon.on"), default("night.floor")], [0.0, 1.0, 0.03]);
    hub.set_param("sun.time", Some(18.5)).unwrap();
    assert_eq!(sun_live::snapshot().time, Some(18.5));
    hub.set_param("sun.time", None).unwrap();
    assert_eq!(sun_live::snapshot().time, None);
    hub.set_param("moon.strength", Some(0.02)).unwrap();
    hub.set_param("night.floor", Some(0.05)).unwrap();
    hub.set_param("moon.colour", Some(0.0)).unwrap();
    let n = day_cycle::night();
    assert_eq!((n.strength, n.floor, n.colour), (Some(0.02), 0.05, [1.0; 3]));
    hub.set_param("moon.strength", None).unwrap();
    hub.set_param("night.floor", None).unwrap();
    hub.set_param("moon.colour", None).unwrap();
    assert_eq!(day_cycle::night().strength, None);
    sun_live::retire();
}
