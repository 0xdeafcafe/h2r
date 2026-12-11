//! `render.flares`' source (docs/extensions/agent/agent-api-render-checks.md,
//! "render.flares"): the lens flare array's in-use entries
//! (`scene_extract::flares`), read from the render's copy of the region
//! that the last frame left (`crate::flare_store`; between frames the
//! guest's region holds the simulation's bytes), each one's test slots as the native
//! query holds them (`render_bridge::native_flare_query::readings`) and
//! what its view's last flare pass made of it
//! (`render_bridge::flare_pass::last_walk`).

use std::collections::HashMap;

use agent_proto_render::{FlareEntry, FlarePass, FlarePassEntry, FlareReflection, FlareSlot, RenderFlares, RenderFlaresParams};
use guest_layout::GuestMemory;
use render_bridge::flare_pass::{LastWalk, VISIBILITY_SCALE};
use render_bridge::native_flare_query::{self as query, SlotReading};
use scene_extract::GuestRead;
use scene_extract::flares::{self as fl, Entry};

/// Registers the source with the agent.
pub fn install() {
    crate::render_agent::set_flares_source(source);
}

/// The guest's memory with the flare region read from the render's copy.
struct Ro<'a> {
    mem: &'a dyn GuestMemory,
    flares: Option<&'a [u8]>,
}

impl GuestRead for Ro<'_> {
    fn read_u32(&self, addr: u32) -> Option<u32> {
        if let Some(bytes) = self.flares
            && (crate::flare_store::BASE..crate::flare_store::END).contains(&addr)
        {
            let i = (addr - crate::flare_store::BASE) as usize;
            return bytes.get(i..i + 4).map(|b| u32::from_le_bytes(b.try_into().expect("four bytes")));
        }
        self.mem.u32(addr).ok()
    }
}

fn byte(ro: &Ro, addr: u32) -> Option<u8> {
    ro.read_u32(addr & !3).map(|w| (w >> (8 * (addr & 3))) as u8)
}

fn source(m: &mut dyn GuestMemory, p: &RenderFlaresParams) -> Result<RenderFlares, String> {
    let names = crate::health::loaded_map_name(m).ok().map(|map| tag_names(&map)).unwrap_or_default();
    let walks: Vec<Option<LastWalk>> = (0..4).map(render_bridge::flare_pass::last_walk).collect();
    let copy = crate::flare_store::render_copy();
    let ro = Ro { mem: &*m, flares: copy.as_deref() };
    let mut flares = collect(&ro, p, &query::readings, &walks, &|datum| names.get(&(datum & 0xffff)).cloned())?;
    flares.dropped = query::counters().into_iter().collect();
    Ok(flares)
}

fn tag_names(map: &str) -> HashMap<u32, String> {
    let Ok((map, _files)) = crate::native_map::open(map) else {
        return HashMap::new();
    };
    map.tags().iter().filter_map(|t| Some((t.id.0 & 0xffff, t.name.clone()?))).collect()
}

/// The answer from the guest's array, the query's slots and the passes'
/// walks.
fn collect(
    ro: &Ro,
    p: &RenderFlaresParams,
    readings: &dyn Fn(u32) -> [SlotReading; 3],
    walks: &[Option<LastWalk>],
    name: &dyn Fn(u32) -> Option<String>,
) -> Result<RenderFlares, String> {
    let unread = |what: &str| format!("the flare array's {what} does not read");
    let count = fl::count(ro).ok_or_else(|| unread("count"))?;
    let frame = ro.read_u32(fl::FRAME).ok_or_else(|| unread("frame"))?;
    let current = ro.read_u32(fl::CURRENT_VIEW).ok_or_else(|| unread("view"))?;
    let scale = ro.read_f32(VISIBILITY_SCALE).ok_or_else(|| unread("visibility scale"))?;
    let mut out = RenderFlares {
        on: byte(ro, fl::ON).ok_or_else(|| unread("enable byte"))? != 0,
        frame,
        array_frame: ro.read_u32(fl::ARRAY_FRAME).ok_or_else(|| unread("frame"))?,
        current_view: (current != u32::MAX).then_some(current),
        count,
        query_set: fl::query_set(frame),
        read_set: fl::read_set(frame),
        sky_sun: Some({
            let r = render_bridge::sky_flare_sun::report();
            agent_proto_render::SkyFlareSun {
                source: r.source.into(),
                live_submits: r.live_submits,
                tag_submits: r.tag_submits,
                moved_lights: r.moved,
                direction: r.direction,
            }
        }),
        ..RenderFlares::default()
    };
    for walk in walks.iter().flatten() {
        out.passes.push(FlarePass {
            view: walk.view,
            frame: walk.frame,
            lenses: walk.entries.len() as u32,
            reflections: walk.entries.iter().map(|e| e.reflections.len() as u32).sum(),
            late_glows: walk.entries.iter().filter(|e| e.late).count() as u32,
        });
    }
    for index in 0..count {
        let e = Entry::read(ro, index).ok_or_else(|| unread("entry"))?;
        if e.flags & 1 == 0 || p.view.is_some_and(|v| v != e.view()) {
            continue;
        }
        let lens = (e.datum != u32::MAX).then(|| name(e.datum)).flatten();
        if let Some(want) = &p.lens
            && !lens.as_deref().is_some_and(|l| l.contains(want.as_str()))
        {
            continue;
        }
        let at = e.payload();
        let f = |o: u32| ro.read_f32(at + o).ok_or_else(|| unread("payload"));
        let lens_flags = if e.datum == u32::MAX {
            0
        } else {
            ro.read_u32(fl::TAGS)
                .and_then(|t| ro.read_u32(t.wrapping_add((e.datum & 0xffff) * 16).wrapping_add(8)))
                .and_then(|tag| byte(ro, tag.wrapping_add(0x28)))
                .map_or(0, u32::from)
        };
        let slots = readings(index)
            .into_iter()
            .enumerate()
            .map(|(set, r)| {
                let (word, bit) = fl::ended_bit(set as u32, index);
                let (state, count) = match r {
                    SlotReading::None => ("none", None),
                    SlotReading::Pending => ("pending", None),
                    SlotReading::Counted(n) => ("counted", Some(n)),
                };
                FlareSlot {
                    set: set as u32,
                    ended: ro.read_u32(word).is_some_and(|w| w & bit != 0),
                    state: state.into(),
                    count,
                }
            })
            .collect();
        let last_pass = walks
            .get(e.view() as usize)
            .and_then(Option::as_ref)
            .and_then(|w| w.entries.iter().find(|x| x.index == index).map(|x| (w.frame, x)))
            .map(|(frame, x)| FlarePassEntry {
                frame,
                stopped: x.stopped.map(str::to_owned),
                visibility: x.visibility,
                own: x.own,
                brightness: x.brightness,
                reflections: x
                    .reflections
                    .iter()
                    .map(|r| FlareReflection { index: r.index, brightness: r.brightness, radius: r.radius, colour: r.colour })
                    .collect(),
                skipped: x.skipped,
                late_glow: x.late,
            });
        out.entries.push(FlareEntry {
            index,
            view: e.view(),
            class: e.class(),
            owner: (e.head >> 6) & 0xfff,
            first_person: e.head & 1 != 0,
            active: e.active(),
            datum: format!("{:#010x}", e.datum),
            lens,
            lens_flags,
            position: [f(4)?, f(8)?, f(0xc)?],
            byte: u32::from(e.byte()),
            visibility: (f32::from(e.byte()) * scale).clamp(0.0, 1.0),
            area: u32::from(e.area()),
            slots,
            last_pass,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::FlatMemory;
    use render_bridge::flare_pass::{EntryWalk, ReflectionMade};

    const TAGS_TABLE: u32 = 0x0060_0000;
    const TAG: u32 = 0x0060_1000;

    /// Two in-use entries (a needle's lens in view 0 seen at byte 128 and a
    /// free one), and the view's last walk of the first.
    fn guest() -> FlatMemory {
        let mut m = FlatMemory::new(0x0040_0000, 0x0030_0000);
        m.set_u8(fl::ON, 1).unwrap();
        m.set_u32(fl::FRAME, 10).unwrap();
        m.set_u32(fl::ARRAY_FRAME, 10).unwrap();
        m.set_u32(fl::CURRENT_VIEW, 0).unwrap();
        m.set_u32(fl::COUNT, 3).unwrap();
        m.set_f32(VISIBILITY_SCALE, 1.0 / 255.0).unwrap();
        m.set_u32(fl::TAGS, TAGS_TABLE).unwrap();
        m.set_u32(TAGS_TABLE + 16 * 7 + 8, TAG).unwrap();
        m.set_u8(TAG + 0x28, 1).unwrap();
        // Entry 0: in use, active, view 0, class 0, owner 0x123, byte 128,
        // area 16, at (1, 2, 3).
        let e = fl::entry_addr(0);
        m.set_u32(e, 128 << 24 | 0x123 << 6).unwrap();
        m.set_u32(e + 4, 16 << 16 | 3).unwrap();
        m.set_u32(e + 8, 0xe001_0007).unwrap();
        for (i, v) in [1.0, 2.0, 3.0].into_iter().enumerate() {
            m.set_f32(e + 0xc + 4 * i as u32, v).unwrap();
        }
        let (word, bit) = fl::ended_bit(fl::query_set(10), 0);
        m.set_u32(word, bit).unwrap();
        // Entry 1: free. Entry 2: in use in view 1, no lens.
        m.set_u32(fl::entry_addr(1) + 4, 0xff80).unwrap();
        m.set_u32(fl::entry_addr(2), 1 << 1).unwrap();
        m.set_u32(fl::entry_addr(2) + 4, 1).unwrap();
        m.set_u32(fl::entry_addr(2) + 8, u32::MAX).unwrap();
        m
    }

    fn walks() -> Vec<Option<LastWalk>> {
        let made = EntryWalk {
            index: 0,
            datum: 0xe001_0007,
            visibility: 0.5,
            own: 0.5,
            brightness: 0.25,
            reflections: vec![ReflectionMade { index: 0, brightness: 0.25, radius: 0.4, colour: [1.0, 0.0, 0.0] }],
            late: true,
            ..EntryWalk::default()
        };
        vec![Some(LastWalk { view: 0, frame: 10, entries: vec![made] }), None, None, None]
    }

    fn readings(index: u32) -> [SlotReading; 3] {
        let mut r = [SlotReading::None; 3];
        if index == 0 {
            r[fl::query_set(10) as usize] = SlotReading::Pending;
            r[fl::read_set(10) as usize] = SlotReading::Counted(9);
        }
        r
    }

    fn name(datum: u32) -> Option<String> {
        (datum & 0xffff == 7).then(|| "effects\\needle".to_owned())
    }

    #[test]
    fn the_in_use_entries_with_their_slots_and_last_pass() {
        let m = guest();
        let r = collect(&Ro { mem: &m, flares: None }, &RenderFlaresParams::default(), &readings, &walks(), &name).unwrap();
        assert!(r.on);
        assert_eq!((r.frame, r.array_frame, r.current_view, r.count), (10, 10, Some(0), 3));
        assert_eq!(r.entries.len(), 2, "the free entry is left out");
        let e = &r.entries[0];
        assert_eq!((e.view, e.class, e.owner, e.active, e.first_person), (0, 0, 0x123, true, false));
        assert_eq!((e.lens.as_deref(), e.lens_flags, e.datum.as_str()), (Some("effects\\needle"), 1, "0xe0010007"));
        assert_eq!((e.byte, e.area, e.position), (128, 16, [1.0, 2.0, 3.0]));
        assert!((e.visibility - 128.0 / 255.0).abs() < 1e-6);
        let q = &e.slots[fl::query_set(10) as usize];
        assert_eq!((q.ended, q.state.as_str(), q.count), (true, "pending", None));
        let read = &e.slots[fl::read_set(10) as usize];
        assert_eq!((read.state.as_str(), read.count), ("counted", Some(9)));
        let pass = e.last_pass.as_ref().expect("walked");
        assert_eq!((pass.frame, pass.brightness, pass.late_glow), (10, 0.25, true));
        assert_eq!(pass.reflections[0].colour, [1.0, 0.0, 0.0]);
        assert_eq!(r.passes, [FlarePass { view: 0, frame: 10, lenses: 1, reflections: 1, late_glows: 1 }]);
        let other = &r.entries[1];
        assert_eq!((other.view, other.lens.as_deref(), other.active, other.last_pass.is_none()), (1, None, false, true));
    }

    /// Between frames the guest's region holds the simulation's bytes (no
    /// entries): the answer reads the render's copy of it.
    #[test]
    fn the_region_is_read_from_the_renders_copy() {
        let rendered = guest();
        let mut copy = vec![0u8; crate::flare_store::LEN];
        rendered.read(crate::flare_store::BASE, &mut copy).unwrap();
        let mut sim = guest();
        sim.write(crate::flare_store::BASE, &vec![0u8; crate::flare_store::LEN]).unwrap();
        let empty = collect(&Ro { mem: &sim, flares: None }, &RenderFlaresParams::default(), &readings, &walks(), &name).unwrap();
        assert!(!empty.on && empty.entries.is_empty());
        let r = collect(&Ro { mem: &sim, flares: Some(&copy) }, &RenderFlaresParams::default(), &readings, &walks(), &name).unwrap();
        assert!(r.on);
        assert_eq!(r.entries.iter().map(|e| e.index).collect::<Vec<_>>(), [0, 2]);
        assert_eq!(r.entries[0].byte, 128);
    }

    #[test]
    fn the_view_and_lens_filters_keep_their_entries() {
        let m = guest();
        let only = |p: RenderFlaresParams| {
            collect(&Ro { mem: &m, flares: None }, &p, &readings, &walks(), &name).unwrap().entries.iter().map(|e| e.index).collect::<Vec<_>>()
        };
        assert_eq!(only(RenderFlaresParams { view: Some(1), lens: None }), [2]);
        assert_eq!(only(RenderFlaresParams { view: None, lens: Some("needle".into()) }), [0]);
        assert!(only(RenderFlaresParams { view: None, lens: Some("rocket".into()) }).is_empty());
    }
}
