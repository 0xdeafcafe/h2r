//! The effects readers and the schematic preview over invented bytes (no
//! game data): an `effe` of one event with a sound part and one particle
//! system, a `prt3`, a `deca`, a `sky `, a `lens`, a `ligh` and a
//! scenario's placed decals.
use map::{FourCC, TagId};

use super::preview;
use super::*;

const BASE: u32 = 0x1000;

/// Invented metadata from [`BASE`].
struct Mem(Vec<u8>);

impl Mem {
    fn new() -> Self {
        Mem(vec![0; 0x4000])
    }
    fn at(&mut self, a: u32) -> &mut [u8] {
        &mut self.0[(a - BASE) as usize..]
    }
    fn u16(&mut self, a: u32, v: u16) {
        self.at(a)[..2].copy_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, a: u32, v: u32) {
        self.at(a)[..4].copy_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, a: u32, v: f32) {
        self.u32(a, v.to_bits());
    }
    fn floats(&mut self, a: u32, v: &[f32]) {
        for (i, x) in v.iter().enumerate() {
            self.f32(a + 4 * i as u32, *x);
        }
    }
    fn block(&mut self, a: u32, n: u32, at: u32) {
        self.u32(a, n);
        self.u32(a + 4, at);
    }
    fn tagref(&mut self, a: u32, group: &[u8; 4], id: u32) {
        self.u32(a, FourCC(*group).as_u32());
        self.u32(a + 4, id);
    }
    /// A property at `a` whose function, at `data`, is a constant `v`
    /// (an unranged constant evaluates 0, mapped onto `[v, v]`).
    fn constant(&mut self, a: u32, data: u32, v: f32) {
        let mut blob = vec![1u8, 0, 0, 0];
        blob.extend(v.to_le_bytes());
        blob.extend(v.to_le_bytes());
        blob.extend([0u8; 8 + 8]);
        self.at(data)[..blob.len()].copy_from_slice(&blob);
        self.u16(a, 0);
        self.u16(a + 2, 0);
        self.u16(a + 4, 0);
        self.u16(a + 6, 0xffff);
        self.u32(a + 8, blob.len() as u32);
        self.u32(a + 0xc, data);
    }
}

impl Bytes for Mem {
    fn bytes(&self, at: u32, n: u32) -> Option<Vec<u8>> {
        let lo = at.checked_sub(BASE)? as usize;
        self.0.get(lo..lo + n as usize).map(<[u8]>::to_vec)
    }
    fn string(&self, id: u32) -> Option<String> {
        (id == 7).then(|| "muzzle".to_owned())
    }
}

const ROOT: u32 = BASE;
const LOCATIONS: u32 = BASE + 0x100;
const EVENTS: u32 = BASE + 0x200;
const PARTS: u32 = BASE + 0x300;
const SYSTEMS: u32 = BASE + 0x400;
const EMITTERS: u32 = BASE + 0x500;
const DATA: u32 = BASE + 0x1000;
const SOUND: u32 = 0xe123_0001;
const PRT3_ID: u32 = 0xe200_0002;

/// One event (delay 0.1 to 0.3 s, one second long) with a sound part on
/// location 0 and one system of one globe emitter: two particles a tick,
/// ten seconds' life, speed 1, radius 0.5.
fn effe() -> Mem {
    let mut m = Mem::new();
    m.u16(ROOT + 4, 0);
    m.block(ROOT + 0xc, 1, LOCATIONS);
    m.u32(LOCATIONS, 7);
    m.block(ROOT + 0x14, 1, EVENTS);
    m.floats(EVENTS + 8, &[0.1, 0.3, 1.0, 1.0]);
    m.block(EVENTS + 0x18, 1, PARTS);
    m.u32(PARTS + 8, FourCC(*b"snd!").as_u32());
    m.tagref(PARTS + 0xc, b"snd!", SOUND);
    m.block(EVENTS + 0x30, 1, SYSTEMS);
    m.tagref(SYSTEMS, b"prt3", PRT3_ID);
    m.u32(SYSTEMS + 8, u32::MAX);
    m.block(SYSTEMS + 0x30, 1, EMITTERS);
    m.tagref(EMITTERS, b"pmov", u32::MAX);
    m.u32(EMITTERS + 0x78, 2);
    for (i, (o, v)) in [(0x08, 2.0), (0x18, 10.0), (0x28, 1.0), (0x7c, 0.5), (0x8c, 0.0)]
        .into_iter()
        .enumerate()
    {
        m.constant(EMITTERS + o, DATA + 0x40 * i as u32, v);
    }
    m.tagref(ROOT + 0x1c, b"lsnd", u32::MAX);
    m
}

#[test]
fn an_effect_reads_its_events_parts_and_systems() {
    let m = effe();
    let e = effect(&m, ROOT);
    assert_eq!(e.locations, ["muzzle"]);
    assert_eq!(e.looping_sound, TagId::NULL);
    assert_eq!(e.events.len(), 1);
    let ev = &e.events[0];
    assert_eq!(ev.parts.len(), 1);
    assert_eq!(ev.parts[0].group, FourCC(*b"snd!"));
    assert_eq!(ev.parts[0].reference, TagId(SOUND));
    assert_eq!(ev.systems.len(), 1);
    assert_eq!(ev.systems[0].particle, TagId(PRT3_ID));
    assert_eq!(ev.systems[0].location, -1);
    let em = &ev.systems[0].emitters[0];
    assert_eq!(em.shape, 2);
    assert_eq!(shape_name(em.shape), "globe");
    assert_eq!(em.prop(0x18).unwrap().value(&[0.0; 17]), 10.0);
    assert_eq!(em.prop(0x7c).unwrap().value(&[0.0; 17]), 0.5);
    // A property's function field, as tag.set and the curve dialog take it.
    assert_eq!(
        path(&em.element, em.prop(0x18).unwrap().function_offset()),
        "+0x14[0].+0x30[0].+0x30[0].+0x20"
    );
}

#[test]
fn the_timeline_runs_the_events_in_order_at_the_middle_of_their_bounds() {
    let m = effe();
    let e = effect(&m, ROOT);
    let t = e.timeline();
    assert_eq!(t.len(), 1);
    assert!((t[0][0] - 0.2).abs() < 1e-6);
    assert!((t[0][1] - 1.2).abs() < 1e-6);
    assert!((e.length() - 1.2).abs() < 1e-6);
}

#[test]
fn the_preview_births_two_a_tick_on_the_globe_moving_out() {
    let m = effe();
    let e = effect(&m, ROOT);
    assert!(preview::effect(&e, 0.1).is_empty(), "nothing before the delay");
    let dots = preview::effect(&e, 0.5);
    // Ticks at 0.2 + k/30 up to 0.5: nine or ten (float rounding at 0.5), two particles each.
    assert!((18..=20).contains(&dots.len()), "{}", dots.len());
    for d in &dots {
        let r = d.position.iter().map(|x| x * x).sum::<f32>().sqrt();
        // Shape 2: the radius 0.5 out, moving out at speed 1 for at most 0.3 s.
        assert!((0.49..=0.81).contains(&r), "{r}");
        assert!(d.age < 0.05);
        // Its life and seconds lived (the age their ratio), its velocity
        // out along the globe at speed 1, and the event's age at 0.5 s.
        assert_eq!(d.life, 10.0);
        assert!((d.age - d.lived / d.life).abs() < 1e-6);
        assert!((0.0..=0.31).contains(&d.lived), "{}", d.lived);
        let speed = d.velocity.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((speed - 1.0).abs() < 1e-4, "{speed}");
        assert!((d.system_age - 0.3).abs() < 1e-5);
    }
    // The same time draws the same particles.
    assert_eq!(dots, preview::effect(&e, 0.5));
}

#[test]
fn the_rendered_preview_births_each_particle_for_its_systems_prt3() {
    let m = effe();
    let e = effect(&m, ROOT);
    let dots = preview::effect(&e, 0.5);
    let by = render::births_by_particle(&e, &dots, 0.5);
    assert_eq!(by.len(), 1);
    assert_eq!(by[0].particle, TagId(PRT3_ID));
    assert_eq!(by[0].births.len(), dots.len());
    for (s, d) in by[0].births.iter().zip(&dots) {
        assert_eq!((s.position, s.age, s.lifetime), (d.position, d.lived, d.life));
        assert_eq!(s.tint, render::WHITE);
    }
    assert_eq!(by[0].look, render::Look::ONE, "an emitter that gives nothing changes nothing");
}

#[test]
fn a_location_of_the_game_s_own_sends_its_particles_that_way() {
    let mut m = effe();
    // The system is at location 0, and its emitter sends them all along x.
    m.u32(SYSTEMS + 8, 0);
    m.u32(EMITTERS + 0x78, 0);
    let mut e = effect(&m, ROOT);
    let along = |e: &Effect| preview::effect(e, 0.5).iter().map(|d| d.velocity.map(f32::round)).collect::<Vec<_>>();
    assert!(along(&e).iter().all(|v| *v == [1.0, 0.0, 0.0]), "a marker is not turned: {:?}", along(&e));
    for w in WAYS {
        e.locations[0] = w.name.to_owned();
        assert!(along(&e).iter().all(|v| *v == w.along), "{}: {:?}", w.name, along(&e));
        // A turn keeps up from becoming its mirror.
        let [x, y, z] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|v| w.turned(v));
        let cross = [x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]];
        assert_eq!(cross, z, "{}", w.name);
    }
    assert!(way("muzzle").is_none());
}

#[test]
fn an_emitter_gives_its_particles_their_size_tint_and_alpha() {
    const BLOB: u32 = DATA + 0x400;
    let mut m = effe();
    m.constant(EMITTERS + 0x48, BLOB, 0.25);
    m.constant(EMITTERS + 0x68, BLOB + 0x40, 0.5);
    // An orange, as the colour of a constant function: the first word.
    m.constant(EMITTERS + 0x58, BLOB + 0x80, 0.0);
    m.u32(BLOB + 0x84, 0xffff_8020);
    let e = effect(&m, ROOT);
    let emitter = &e.events[0].systems[0].emitters[0];
    assert_eq!(emitter.prop(0x58).unwrap().name, "Particle tint");
    let dots = preview::effect(&e, 0.5);
    let given = preview::given(emitter, &dots[0], 0.5);
    assert_eq!(given, preview::Given { alpha: 0.5, tint: 0x00ff_8020, size: 0.25 });
    let by = render::births_by_particle(&e, &dots, 0.5);
    assert_eq!(by.len(), 1, "one look for them all");
    assert_eq!(by[0].look, render::Look { alpha: 0.5, size: 0.25 });
    assert!(by[0].births.iter().all(|s| s.tint == 0x0020_80ff), "red moves to the low byte");
}

#[test]
fn fx_render_plays_an_effect_at_its_first_burst_and_says_what_it_leaves_out() {
    use render::picture::{self as pic, Framing, Orbit, Subject};
    let e = effect(&effe(), ROOT);
    // The event starts at 0.2 s: the first tick with a particle.
    let first = pic::first_burst(&e).unwrap();
    assert!((0.19..=0.24).contains(&first), "{first}");
    let plan = pic::plan(&Subject::Effect(e.clone()), None, Orbit::default(), [480, 320]);
    assert_eq!(plan.time, first);
    assert_eq!(plan.first_burst, Some(first));
    assert!((plan.length - 1.2).abs() < 1e-6);
    assert_eq!(plan.draws.len(), 1);
    assert_eq!(plan.draws[0].particle, TagId(PRT3_ID));
    assert!(plan.particles() > 0);
    assert_eq!(plan.parts, 1, "the sound part");
    assert!(plan.warnings.iter().any(|w| w.contains("1 part ")), "{:?}", plan.warnings);
    let Framing::Orbit { distance, fitted, .. } = plan.framing else { panic!("an effect orbits") };
    assert!(fitted && distance > 0.0);

    // Before the delay: nothing yet, and where the first burst is.
    let early = pic::plan(&Subject::Effect(e.clone()), Some(0.1), Orbit::default(), [480, 320]);
    assert_eq!(early.particles(), 0);
    assert!(early.warnings.iter().any(|w| w.contains("first burst")), "{:?}", early.warnings);
    // Past the end, and a distance asked for is kept.
    let orbit = Orbit { distance: Some(9.0), ..Orbit::default() };
    let late = pic::plan(&Subject::Effect(e.clone()), Some(5.0), orbit, [480, 320]);
    assert!(late.warnings.iter().any(|w| w.contains("past the effect")), "{:?}", late.warnings);
    assert!(matches!(late.framing, Framing::Orbit { distance: 9.0, fitted: false, .. }));

    // A prt3 played in an effect that emits it draws that effect's births;
    // in one that does not, it says so.
    let read = particle(&Mem::new(), ROOT);
    let within = Subject::Particle { particle: TagId(PRT3_ID), read: read.clone(), within: Some((TagId(1), e.clone())) };
    let p = pic::plan(&within, None, Orbit::default(), [480, 320]);
    assert_eq!(p.particles(), plan.particles());
    assert!(!p.warnings.iter().any(|w| w.contains("does not emit")), "{:?}", p.warnings);
    let other = Subject::Particle { particle: TagId(0xe200_0099), read, within: Some((TagId(1), e)) };
    let p = pic::plan(&other, None, Orbit::default(), [480, 320]);
    assert!(p.warnings.iter().any(|w| w.contains("does not emit")), "{:?}", p.warnings);
}

#[test]
fn the_editor_opens_at_the_earliest_peak_in_particle_count() {
    let e = effect(&effe(), ROOT);
    let first = render::picture::first_burst(&e).unwrap();
    let peak = render::picture::peak_burst(&e).unwrap();
    let at = |t| preview::effect(&e, t).len();
    assert!(at(peak) > at(first));
    let last = (e.length() / preview::TICK).ceil() as u32;
    for tick in 0..=last {
        let t = tick as f32 * preview::TICK;
        assert!(at(t) <= at(peak));
        if t < peak {
            assert!(at(t) < at(peak), "an earlier tick matched the peak");
        }
    }
}

#[test]
fn shapes_follow_the_engines_table() {
    let d = [0.25, 0.5, 0.3, 0.7];
    let (p, dir) = preview::shape(0, 0.0, 1.0, d);
    assert_eq!(p, [0.0; 3]);
    assert!((dir[0] - 1.0).abs() < 1e-6, "a sprayer of no angle fires along +x");
    let (p, dir) = preview::shape(3, 0.0, 2.0, d);
    let len = p.iter().map(|x| x * x).sum::<f32>().sqrt();
    assert!((len - 2.0).abs() < 1e-4);
    for i in 0..3 {
        assert!((dir[i] + p[i] / len).abs() < 1e-4, "implode points in");
    }
    let (p, dir) = preview::shape(8, 0.0, 1.0, d);
    assert_eq!(p[0], 0.0);
    assert_eq!(dir, [0.0, 0.0, 1.0]);
}

#[test]
fn a_particle_reads_its_curves_and_parameters() {
    let mut m = Mem::new();
    m.tagref(ROOT + 0xc, b"stem", 0xe300_0003);
    m.block(ROOT + 0x14, 1, BASE + 0x100);
    m.u32(BASE + 0x100, 7);
    m.tagref(BASE + 0x108, b"bitm", 0xe400_0004);
    m.constant(ROOT + 0x2c, DATA, 0.5);
    m.constant(ROOT + 0x3c, DATA + 0x40, 0.25);
    m.tagref(ROOT + 0x6c, b"effe", u32::MAX);
    m.tagref(ROOT + 0x74, b"effe", u32::MAX);
    let p = particle(&m, ROOT);
    assert_eq!(p.template, TagId(0xe300_0003));
    assert_eq!(p.parameters[0].name, "muzzle");
    assert_eq!(p.sprite().unwrap().bitmap, TagId(0xe400_0004));
    let dot = preview::Dot {
        position: [0.0; 3],
        age: 0.5,
        random: [0.0; 4],
        ..Default::default()
    };
    let (colour, size) = preview::look(Some(&p), &dot);
    assert_eq!(size, 0.25);
    // No colour curve: white, at the alpha curve's half.
    assert_eq!(colour >> 24, 128);
    assert_eq!(colour & 0xff_ffff, 0xff_ffff);
}

#[test]
fn a_decal_fades_after_its_lifetime() {
    let mut m = Mem::new();
    m.floats(ROOT + 0x10, &[0.5, 1.0]);
    m.floats(ROOT + 0x34, &[10.0, 10.0, 4.0, 4.0]);
    m.tagref(ROOT + 0x88, b"bitm", 0xe400_0004);
    let d = decal(&m, ROOT);
    assert_eq!(d.radius, [0.5, 1.0]);
    assert_eq!(d.bitmap, TagId(0xe400_0004));
    assert_eq!(d.opacity(5.0), 1.0);
    assert!((d.opacity(12.0) - 0.5).abs() < 1e-6);
    assert_eq!(d.opacity(20.0), 0.0);
}

#[test]
fn placed_decals_name_their_palette_entry() {
    let mut m = Mem::new();
    m.block(ROOT + SCNR_DECAL_PALETTE, 2, BASE + 0x100);
    m.tagref(BASE + 0x100, b"deca", 0xe500_0005);
    m.tagref(BASE + 0x108, b"deca", 0xe600_0006);
    m.block(ROOT + SCNR_DECALS, 2, BASE + 0x200);
    m.u16(BASE + 0x200, 1);
    m.floats(BASE + 0x204, &[1.0, 2.0, 3.0]);
    m.u16(BASE + 0x210, 9);
    let placed = placed_decals(&m, ROOT);
    assert_eq!(placed.len(), 2);
    assert_eq!(placed[0].decal, TagId(0xe600_0006));
    assert_eq!(placed[0].position, [1.0, 2.0, 3.0]);
    assert_eq!(placed[0].normal(), [-1.0, 0.0, 0.0], "it points into the surface");
    let floor = Placed { pitch: -127, ..placed[0].clone() };
    assert!((floor.normal()[2] - 1.0).abs() < 1e-6);
    assert_eq!(placed[1].decal, TagId::NULL, "past the palette");
}

#[test]
fn a_sky_reads_its_fog_and_lights() {
    let mut m = Mem::new();
    m.tagref(ROOT, b"mode", 0xe700_0007);
    m.block(ROOT + 0x48, 1, BASE + 0x100);
    m.floats(BASE + 0x100, &[0.2, 0.3, 0.4, 0.5, 0.0, 200.0]);
    m.block(ROOT + 0x78, 1, BASE + 0x200);
    m.floats(BASE + 0x20c, &[0.0, std::f32::consts::FRAC_PI_2]);
    m.tagref(BASE + 0x214, b"lens", u32::MAX);
    m.block(BASE + 0x22c, 1, BASE + 0x300);
    m.floats(BASE + 0x308, &[1.0, 0.9, 0.8, 2.0]);
    let s = sky(&m, ROOT);
    assert_eq!(s.model, TagId(0xe700_0007));
    assert_eq!(s.fogs.len(), 1);
    assert_eq!(s.fogs[0].colour, [0.2, 0.3, 0.4]);
    assert_eq!(s.fogs[0].opaque, 200.0);
    assert_eq!(s.lights[0].colour, Some([1.0, 0.9, 0.8]));
    assert_eq!(s.lights[0].power, Some(2.0));
    let d = preview::sun_direction(s.lights[0].yaw, s.lights[0].pitch);
    assert!((d[2] - 1.0).abs() < 1e-6, "a pitch of a quarter turn is straight up");
}

#[test]
fn a_lens_and_a_light_read() {
    let mut m = Mem::new();
    m.floats(ROOT, &[0.1, 0.2]);
    m.block(ROOT + 0x40, 1, BASE + 0x100);
    m.floats(BASE + 0x108, &[0.4]);
    m.floats(BASE + 0x124, &[1.0, 0.5, 0.0]);
    let l = lens(&m, ROOT);
    assert_eq!(l.reflections[0].position, 0.4);
    assert_eq!(l.reflections[0].tint, [1.0, 0.5, 0.0]);
    let mut m = Mem::new();
    m.u16(ROOT + 4, 2);
    m.f32(ROOT + 0x30, 12.0);
    m.floats(ROOT + 0x58, &[1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let g = light(&m, ROOT);
    assert_eq!(LIGHT_KINDS[usize::from(g.kind)], "frustum");
    assert_eq!(g.cutoff_distance, 12.0);
    assert_eq!(g.diffuse, [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
}

#[test]
fn the_json_names_each_part_by_type_and_tag() {
    let m = effe();
    let label = |id: TagId| format!("tag {:#x}", id.0);
    let v = json(&Read::Effect(effect(&m, ROOT)), &label);
    assert_eq!(v["kind"], "effect");
    let part = &v["events"][0]["parts"][0];
    assert_eq!(part["type"], "snd!");
    assert_eq!(part["tag"], format!("tag {SOUND:#x}"));
    assert_eq!(part["path"], "+0x14[0].+0x18[0].+0xc");
    let em = &v["events"][0]["particle_systems"][0]["emitters"][0];
    assert_eq!(em["shape_name"], "globe");
    assert_eq!(em["properties"][1]["type"], "constant");
}

#[test]
fn the_orbit_camera_puts_the_origin_in_the_middle() {
    let (p, z) = preview::project([0.0; 3], 0.3, 0.4, 5.0).unwrap();
    assert!((p[0] - 0.5).abs() < 1e-5 && (p[1] - 0.5).abs() < 1e-5);
    assert!((z - 5.0).abs() < 1e-4);
    // Up is up on the picture.
    let (up, _) = preview::project([0.0, 0.0, 1.0], 0.0, 0.0, 5.0).unwrap();
    assert!(up[1] < 0.5);
    // Behind the camera draws nothing.
    assert!(preview::project([-10.0, 0.0, 0.0], 0.0, 0.0, 5.0).is_none());
}

#[test]
fn a_block_whose_count_runs_off_the_bytes_reads_empty() {
    let mut m = Mem::new();
    m.block(ROOT + 0x14, 200, BASE + 0x3f00);
    assert!(effect(&m, ROOT).events.is_empty());
}
