//! The late pass's light flares (`0x0002c340`, which the scene passes call
//! at `0x0002c15f`, after the second fog's fans; docs/graphics/d3d-visibility.md,
//! "Lens flares"). The native views cut the scene passes, so nothing
//! submitted a light's lens flare or light volume, or the sky's flares: a
//! weapon's charge glow (the plasma pistol's `overcharge` and
//! `overcharge_fp` lights, whose `lens` is the glowing ball at the
//! muzzle) never drew.
//!
//! With AL set (the scene passes' third argument, [`super::late::gate`])
//! `0x0002c340` walks the main view's visible-light list `[0x00547f98]`
//! (`0x00163cd0` with ebx `0xffff`, which calls back for every entry) with
//! the callback `0x000c3340(light, 0xffff)`, then tail-jumps to the sky's
//! flares `0x0003eec0`. The callback submits the light's `lens` (`ligh
//! +0x94`) at its marker through `0x0002dba0` (a weapon's light at the
//! first-person model's marker, `0x001662a1`) and queues its light volume
//! (`ligh +0xa0`) through `0x00042850`. The list is the Rust gather's
//! ([`crate::native_lights::visible_handles`], equal to the guest's append
//! order); `0x00163cd0` and the list are not made in guest memory. Both
//! guest bodies run as they are.

use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

/// A light's flare and light volume submit `0x000c3340`: stack
/// `(light, 0xffff)`, `ret 8`.
pub const LIGHT_SUBMIT: u32 = 0x000c_3340;
/// The second word `0x00163cd0` passes every callback (`0x0002c351`).
const ANY: u32 = 0xffff;
/// The sky's flares `0x0003eec0`: no arguments, `ret`.
pub const SKY_SUBMIT: u32 = 0x0003_eec0;
const RESERVE: u32 = 0x80;

/// Image entries [`submit`] calls.
pub const GUEST_CALLS: &[u32] = &[LIGHT_SUBMIT, SKY_SUBMIT];

/// What `0x0002c340` does for the view whose visible lights are `lights`.
pub(super) async fn submit(cx: &Cx, lights: &[u32]) -> Result<(), EntryError> {
    for &light in lights {
        cx.call(GuestCall::new(LIGHT_SUBMIT).args([light, ANY]).reserve(RESERVE)).await?;
    }
    // The sky's flares sit where the sky light's yaw and pitch put them.
    // The live sun (Studio's Environment, `sun.time`, `render.sun`) moves
    // every other sun in the frame, so the lights that are the tag's sun
    // hold the live one's angles for the call and then the tag's again.
    // A sky that does not read leaves the sun un-noted; the flares are
    // still submitted.
    if let Err(fault) = cx.read(|m| note_fallback(m)) {
        crate::gap::once(format_args!("one_frame lights: the sky tag's sun does not read ({fault:?}); no fallback sun noted"));
    }
    // Test the same eye and solar direction the sky submission uses.
    // Object lights above are independent. Skip before changing the tag
    // or turning existing entries, so no unrelated lens is displaced.
    if cx.read(|m| crate::native_flare_draw::sky_blocked(m)) {
        return Ok(());
    }
    let live = live_sun();
    let moved = match live {
        Some((tag, live)) => cx.write(|m| move_sky_lights(m, tag, live))?,
        None => Vec::new(),
    };
    // `flare.sky` 0: the sky's flares are left out, to isolate them live.
    let called = if native_render::flare_debug::sky_on() {
        cx.call(GuestCall::new(SKY_SUBMIT).reserve(RESERVE)).await.map(|_| ())
    } else {
        Ok(())
    };
    if !moved.is_empty() {
        cx.write(|m| restore(m, &moved))?;
    }
    called?;
    // Where the sky's records did not give the sun's lights, the entries
    // the call made toward the tag's sun are turned to the live one about
    // the eye, at the same distance.
    let turned = match live {
        Some((Some(tag), live)) if moved.is_empty() => cx.write(|m| turn_sky_entries(m, tag, live))?,
        _ => 0,
    };
    // `render.flares`' `sky_sun`: which sun placed them.
    let placed = !moved.is_empty() || turned > 0;
    crate::sky_flare_sun::note(live.filter(|_| placed).map(|(_, l)| l), moved.len() as u32 + turned);
    Ok(())
}

/// A flare entry's point: the three floats after the payload's datum.
const ENTRY_POINT: u32 = 12;
/// A flare entry's facing: three bytes at the payload's `+0x10`.
const ENTRY_FACING: u32 = 8 + 0x10;

/// `v` turned by the rotation that takes unit `from` to unit `to`.
fn turn(v: [f32; 3], from: [f32; 3], to: [f32; 3]) -> [f32; 3] {
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let c = dot(from, to);
    if c < -0.9999 {
        // Opposite: a half turn about any axis across `from`.
        return [-v[0], -v[1], v[2]];
    }
    // Rodrigues with k = from x to (|k| = sin): v c + (k x v) + k (k.v) / (1 + c).
    let k = cross(from, to);
    let kv = cross(k, v);
    let kd = dot(k, v) / (1.0 + c);
    [0, 1, 2].map(|i| v[i] * c + kv[i] + k[i] * kd)
}

/// How close an entry's direction from the eye is to the tag's sun to be
/// the sun's flare (cosine; about 2.5 degrees).
const ON_SUN: f32 = 0.999;

/// The in-use flare entries whose point lies toward the tag's sun from the
/// eye, moved to the same distance toward `live`. Answers how many.
fn turn_sky_entries(m: &mut dyn GuestMemory, tag: [f32; 3], live: [f32; 3]) -> Result<u32, MemFault> {
    use scene_extract::flares as fl;
    let eye = [m.f32(fl::CAMERA_POSITION)?, m.f32(fl::CAMERA_POSITION + 4)?, m.f32(fl::CAMERA_POSITION + 8)?];
    let count = (m.u32(fl::COUNT)? as i32).clamp(0, fl::MAX_ENTRIES as i32) as u32;
    let mut turned = 0;
    for index in 0..count {
        let at = fl::entry_addr(index);
        if m.u32(at + 4)? & 1 == 0 {
            continue;
        }
        let p = at + ENTRY_POINT;
        let point = [m.f32(p)?, m.f32(p + 4)?, m.f32(p + 8)?];
        let d = [point[0] - eye[0], point[1] - eye[1], point[2] - eye[2]];
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if !(len > 0.0) || (d[0] * tag[0] + d[1] * tag[1] + d[2] * tag[2]) / len < ON_SUN {
            continue;
        }
        for k in 0..3 {
            m.set_f32(p + 4 * k as u32, eye[k] + live[k] * len)?;
        }
        // The facing the lens fades by (three bytes, `b k - 1`) turns with
        // it, or the lens reads as seen from the side and draws nothing.
        let scale = m.f32(fl::k::DIRECTION)?;
        let facing = at + ENTRY_FACING;
        let mut f = [0.0f32; 3];
        for (k, v) in f.iter_mut().enumerate() {
            *v = f32::from(m.u8(facing + k as u32)?) * scale - 1.0;
        }
        for (k, v) in turn(f, tag, live).into_iter().enumerate() {
            m.set_u8(facing + k as u32, ((v + 1.0) / scale).round().clamp(0.0, 255.0) as u8)?;
        }
        turned += 1;
    }
    Ok(turned)
}

/// The scenario's pointer (`0x004e0350`: the scnr tag's metadata, published
/// by the cache loader, docs/retail/live-gamestate.md), its skies block and
/// the tag table (`0x004e3b44`, 16-byte entries whose `+8` is the data).
///
/// The skies block is the scenario's `+0x8` (count) and `+0xc` (data):
/// 8-byte tag references, group at `+0`, the sky tag's datum at `+4`. This
/// is the layout the map reader takes (`cmd_live::live_sky::scenario_skies`,
/// `SCENARIO_SKIES`) and the retail code reads: the sky pick `0x0014b360`
/// (`0x0014b38d..0x0014b3c4`) indexes the scenario's `+0x8` block by the
/// camera cluster's sky index (cluster `+0x6e`), and `0x0002b865` passes
/// that index to the sky draw `0x0003ede0` (docs/games/h1/multiplayer/notes/
/// 2026-12-05-multiplayer-structure-reference.md, "The sky is Halo 1's").
/// `+0x348` is not the skies: a different block, whose 16-byte elements
/// read as a float or a stale datum on Zanzibar and Delta Approach.
const SCENARIO: u32 = 0x004e_0350;
const SKIES: u32 = 0x8;
/// The most skies a scenario names (a cluster's sky index is a signed byte).
const MAX_SKIES: u32 = 128;
const TAGS: u32 = 0x004e_3b44;
/// A sky tag's lights block (count `+0x78`, data `+0x7c`, 0x34-byte
/// elements with the yaw at `+0xc` and the pitch at `+0x10`).
const LIGHTS: u32 = 0x78;
const LIGHT_SIZE: u32 = 0x34;
/// A tag table entry's group (`+0`, the four letters big-endian): a sky's.
const SKY_GROUP: u32 = u32::from_be_bytes(*b"sky ");
/// Lights more than this in one sky read as a misread block.
const MAX_LIGHTS: u32 = 16;

/// The sky tag's data for skies block entry `datum`, or `None` when the tag
/// table's entry is not that datum's sky: a misread entry must never be
/// written through ([`move_sky_lights`] writes the lights' angles), so the
/// entry's group and datum (`+0`, `+4`) are checked before its data (`+8`)
/// is taken, and a lights block that is empty, longer than [`MAX_LIGHTS`]
/// or at a null address reads as none.
fn sky_of(m: &dyn GuestMemory, tags: u32, datum: u32) -> Result<Option<(u32, u32, u32)>, MemFault> {
    if datum == u32::MAX {
        return Ok(None);
    }
    let entry = tags.wrapping_add((datum & 0xffff) << 4);
    if m.u32(entry)? != SKY_GROUP || m.u32(entry.wrapping_add(4))? != datum {
        crate::gap::once(format_args!(
            "sky lights: the scenario's sky entry {datum:#010x} is not a sky in the tag table; its lights are not read or moved"
        ));
        return Ok(None);
    }
    let sky = m.u32(entry.wrapping_add(8))?;
    if sky == 0 {
        return Ok(None);
    }
    let (n, lights) = (m.u32(sky.wrapping_add(LIGHTS))?, m.u32(sky.wrapping_add(LIGHTS + 4))?);
    Ok((n > 0 && n <= MAX_LIGHTS && lights != 0).then_some((sky, n, lights)))
}

/// Two directions this close (a unit vector's components) are one sun.
const SAME: f32 = 1e-3;

/// A sky light's angles as the tag had them: put back after the call.
#[derive(Debug, PartialEq)]
struct Moved {
    light: u32,
    yaw: u32,
    pitch: u32,
}

/// Whether the sun last noted is [`note_fallback`]'s.
static OURS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The sky tag's sun as the guest has it: the first light of the first
/// sky that has one, turned above the horizon as
/// `native_render::level_world::sky_sun` takes it.
fn sky_tag_sun(m: &dyn GuestMemory) -> Result<Option<[f32; 3]>, MemFault> {
    let scenario = m.u32(SCENARIO)?;
    if scenario == 0 {
        return Ok(None);
    }
    let (count, skies) = (m.u32(scenario.wrapping_add(SKIES))?, m.u32(scenario.wrapping_add(SKIES + 4))?);
    let tags = m.u32(TAGS)?;
    for i in 0..count.min(MAX_SKIES) {
        let datum = m.u32(skies.wrapping_add(i * 8 + 4))?;
        let Some((_, _, light)) = sky_of(m, tags, datum)? else {
            continue;
        };
        let d = native_render::sun_live::sun_direction(m.f32(light + 0xc)?, m.f32(light + 0x10)?);
        return Ok(Some(if d[2] < 0.0 { d.map(|c| -c) } else { d }));
    }
    Ok(None)
}

/// Notes the world's sun from the sky tag and the live sun
/// (`sun_live::light`) when the world stage has noted none this run (it
/// notes through the cascades' or the Lighting row's sun frame, which the
/// editor's held game need not reach): the flares, the Sun Glare, the
/// shafts and `render.sun` read the noted sun, and the world stage's own
/// note replaces this one.
fn note_fallback(m: &dyn GuestMemory) -> Result<(), MemFault> {
    // A sun noted by the world stage stands; one this noted is made again
    // each frame, so the live sun moves it.
    if native_render::sun_live::noted_light().is_some() && !OURS.load(std::sync::atomic::Ordering::Relaxed) {
        return Ok(());
    }
    // The sky tag's first light, or the tag's sun a world stage noted
    // before (`render.sun`'s `tag`) when the sky's records do not give one.
    if let Some(tag) = sky_tag_sun(m)?.or_else(native_render::sun_live::noted_tag) {
        OURS.store(true, std::sync::atomic::Ordering::Relaxed);
        native_render::sun_live::note_tag(tag);
        let light = native_render::sun_live::light(tag);
        native_render::sun_live::note_light(Some(light));
        native_render::glamour::note_world_sun(Some(tag), false, |_| light.to_light);
        native_render::atmosphere::note_live_tint();
    }
    Ok(())
}

/// The tag's sun and the sun the frame has, when the live override moved
/// it (`None`: the tag's own, so the flares are left as retail draws them).
fn live_sun() -> Option<(Option<[f32; 3]>, [f32; 3])> {
    let live = native_render::sun_live::noted_light()?.to_sun;
    let tag = native_render::sun_live::noted_tag();
    tag.is_none_or(|t| differs(t, live)).then_some((tag, live))
}

fn differs(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).any(|(x, y)| (x - y).abs() > SAME)
}

/// The sky lights that are the sun `tag` (the first light of a sky none
/// is, as `level_world::sky_sun` takes the first) set to the angles of
/// `live`; what they were, to put back.
fn move_sky_lights(m: &mut dyn GuestMemory, tag: Option<[f32; 3]>, live: [f32; 3]) -> Result<Vec<Moved>, MemFault> {
    let (yaw, pitch) = native_render::sun_live::yaw_pitch(live);
    let mut moved = Vec::new();
    let scenario = m.u32(SCENARIO)?;
    if scenario == 0 {
        return Ok(moved);
    }
    let (count, skies) = (m.u32(scenario.wrapping_add(SKIES))?, m.u32(scenario.wrapping_add(SKIES + 4))?);
    let tags = m.u32(TAGS)?;
    for i in 0..count.min(MAX_SKIES) {
        let datum = m.u32(skies.wrapping_add(i * 8 + 4))?;
        let Some((_, n, lights)) = sky_of(m, tags, datum)? else {
            continue;
        };
        let mut picked = Vec::new();
        for k in 0..n {
            let light = lights.wrapping_add(k * LIGHT_SIZE);
            let at = native_render::sun_live::sun_direction(m.f32(light + 0xc)?, m.f32(light + 0x10)?);
            if tag.is_some_and(|t| !differs(at, t)) {
                picked.push(light);
            }
        }
        if picked.is_empty() {
            picked.push(lights);
        }
        for light in picked {
            moved.push(Moved { light, yaw: m.u32(light + 0xc)?, pitch: m.u32(light + 0x10)? });
            m.set_f32(light + 0xc, yaw)?;
            m.set_f32(light + 0x10, pitch)?;
        }
    }
    Ok(moved)
}

fn restore(m: &mut dyn GuestMemory, moved: &[Moved]) -> Result<(), MemFault> {
    for l in moved {
        m.set_u32(l.light + 0xc, l.yaw)?;
        m.set_u32(l.light + 0x10, l.pitch)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::entry::{self, EntryFuture, Regs, Ret};
    use guest_layout::testing::FakeGuest;

    const STACK: u32 = 0x0030_0000;

    #[test]
    fn each_visible_light_is_submitted_in_list_order_then_the_skys_flares() {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x1000, 0x2000);
        let lights = [0xe001_0004, 0xe002_0001, 0xe003_0007];
        let body = move |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                submit(&cx, &lights).await?;
                Ok(Ret::new(0, 0))
            })
        };
        let run = entry::testing::run(&body, g, Regs { esp: STACK, ..Default::default() }, |_, _| Regs::default());
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        let calls: Vec<_> = run.calls.iter().map(|c| (c.target, c.args.clone())).collect();
        assert_eq!(
            calls,
            [
                (LIGHT_SUBMIT, vec![0xe001_0004, ANY]),
                (LIGHT_SUBMIT, vec![0xe002_0001, ANY]),
                (LIGHT_SUBMIT, vec![0xe003_0007, ANY]),
                (SKY_SUBMIT, vec![]),
            ]
        );
    }

    #[test]
    fn a_view_with_no_visible_light_still_submits_the_skys_flares() {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x1000, 0x2000);
        let body = |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                submit(&cx, &[]).await?;
                Ok(Ret::new(0, 0))
            })
        };
        let run = entry::testing::run(&body, g, Regs { esp: STACK, ..Default::default() }, |_, _| Regs::default());
        assert_eq!(run.calls.iter().map(|c| c.target).collect::<Vec<_>>(), [SKY_SUBMIT]);
    }

    /// A scenario with one sky of two lights: the first is the tag's sun,
    /// the second another way.
    fn scene() -> (FakeGuest, [f32; 3]) {
        let (scenario, skies, tags, sky, lights) = (0x0040_0000, 0x0040_1000, 0x0040_2000, 0x0040_3000, 0x0040_4000);
        let tag = native_render::sun_live::sun_direction(-0.87, 0.61);
        let mut g = FakeGuest::new();
        g.put_u32(SCENARIO, scenario).put_u32(TAGS, tags);
        // Per the retail layout: count at +0x8, data at +0xc, 8-byte
        // references (group, datum). Other bytes of the scenario are what
        // the old (wrong) +0x348 read would take: a float, not a sky.
        g.put_u32(scenario + SKIES, 2).put_u32(scenario + SKIES + 4, skies);
        g.put_u32(scenario + 0x348, 1).put_u32(scenario + 0x34c, 0x3f80_0000);
        g.put_u32(skies, SKY_GROUP).put_u32(skies + 4, 0xe000_0003);
        // A second element that is not a sky tag (a stale datum) is skipped.
        g.put_u32(skies + 8, SKY_GROUP).put_u32(skies + 12, 0xe000_0009);
        g.put_u32(tags + (3 << 4), SKY_GROUP).put_u32(tags + (3 << 4) + 4, 0xe000_0003).put_u32(tags + (3 << 4) + 8, sky);
        g.put_u32(sky + LIGHTS, 2).put_u32(sky + LIGHTS + 4, lights);
        g.put_f32(lights + 0xc, -0.87).put_f32(lights + 0x10, 0.61);
        g.put_f32(lights + LIGHT_SIZE + 0xc, 2.0).put_f32(lights + LIGHT_SIZE + 0x10, 0.2);
        (g, tag)
    }

    #[test]
    fn the_sky_flares_stand_where_the_live_sun_does_and_the_tags_angles_come_back() {
        let (mut g, tag) = scene();
        // Dawn: low and to the right of the tag's high sun.
        let live = native_render::sun_live::sun_direction(0.4, 0.05);
        let moved = move_sky_lights(&mut g, Some(tag), live).unwrap();
        assert_eq!(moved.len(), 1, "only the light that is the tag's sun moves");
        let first = 0x0040_4000;
        // What 0x3eec0 builds from the record is the live sun's direction.
        let seen = native_render::sun_live::sun_direction(g.f32(first + 0xc).unwrap(), g.f32(first + 0x10).unwrap());
        assert!(!differs(seen, live), "{seen:?} against {live:?}");
        assert_eq!(g.f32(first + LIGHT_SIZE + 0xc).unwrap(), 2.0, "the other light stays");
        restore(&mut g, &moved).unwrap();
        assert_eq!((g.f32(first + 0xc).unwrap(), g.f32(first + 0x10).unwrap()), (-0.87, 0.61));
    }

    /// A skies entry whose tag table entry is another tag (or another
    /// datum's) is not written through: nothing moves and nothing is read
    /// as the tag's sun.
    #[test]
    fn a_sky_entry_that_is_not_a_sky_is_never_written() {
        let (mut g, tag) = scene();
        let live = native_render::sun_live::sun_direction(0.4, 0.05);
        g.put_u32(0x0040_2000 + (3 << 4), u32::from_be_bytes(*b"bitm"));
        assert!(move_sky_lights(&mut g, Some(tag), live).unwrap().is_empty());
        assert_eq!(sky_tag_sun(&g).unwrap(), None);
        assert_eq!(g.f32(0x0040_4000 + 0xc).unwrap(), -0.87, "the light is untouched");
        let (mut g, _) = scene();
        g.put_u32(0x0040_2000 + (3 << 4) + 4, 0xe001_0003);
        assert!(move_sky_lights(&mut g, Some(tag), live).unwrap().is_empty(), "a stale datum is not this sky");
    }

    #[test]
    fn a_flare_entry_toward_the_tags_sun_turns_to_the_live_one_about_the_eye() {
        use scene_extract::flares as fl;
        let tag = native_render::sun_live::sun_direction(0.1, 0.5);
        let live = native_render::sun_live::sun_direction(3.5, 0.2);
        let eye = [100.0, -112.0, 30.0];
        let mut g = FakeGuest::new();
        g.put_f32(fl::CAMERA_POSITION, eye[0]).put_f32(fl::CAMERA_POSITION + 4, eye[1]).put_f32(fl::CAMERA_POSITION + 8, eye[2]);
        g.put_u32(fl::COUNT, 2);
        // Entry 0 the sun's, 1000 out; entry 1 a lamp beside the eye.
        let (sun, lamp) = (fl::entry_addr(0), fl::entry_addr(1));
        g.put_u32(sun + 4, 3).put_u32(lamp + 4, 3);
        for k in 0..3u32 {
            g.put_f32(sun + ENTRY_POINT + 4 * k, eye[k as usize] + tag[k as usize] * 1000.0);
            g.put_f32(lamp + ENTRY_POINT + 4 * k, eye[k as usize] + 2.0);
        }
        g.put_f32(fl::k::DIRECTION, 2.0 / 255.0);
        assert_eq!(turn_sky_entries(&mut g, tag, live).unwrap(), 1);
        assert!(turn(tag, tag, live).iter().zip(live).all(|(a, b)| (a - b).abs() < 1e-5), "the rotation takes the tag's sun to the live one");
        let at = |a: u32, k: u32| g.f32(a + ENTRY_POINT + 4 * k).unwrap();
        for k in 0..3u32 {
            assert!((at(sun, k) - (eye[k as usize] + live[k as usize] * 1000.0)).abs() < 1e-2);
            assert_eq!(at(lamp, k), eye[k as usize] + 2.0, "the lamp stays");
        }
    }

    #[test]
    fn with_no_sun_noted_the_sky_tag_and_the_live_sun_are() {
        let (g, tag) = scene();
        native_render::sun_live::note_light(None);
        note_fallback(&g).unwrap();
        let noted = native_render::sun_live::noted_light().expect("noted from the sky tag");
        assert!(!differs(noted.to_sun, tag), "no override: the tag's own sun");
        assert!(!differs(native_render::sun_live::noted_tag().unwrap(), tag));
        assert!(native_render::glamour::sun().is_some());
        native_render::sun_live::note_light(None);
    }

    #[test]
    fn a_sun_the_tags_own_moves_nothing() {
        assert!(!differs([0.5, 0.5, 0.7], [0.5, 0.5002, 0.7]));
        assert!(differs([0.5, 0.5, 0.7], [0.5, 0.4, 0.7]));
    }
}
