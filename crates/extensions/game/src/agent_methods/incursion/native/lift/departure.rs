//! Play a transport exit or a carrier airborne clip on the biped's own primary animation channel.
//! The aircraft has no attached passengers. Attaching a reserve would transfer
//! squad ownership and vehicle_unload cannot target a checked landing column.
use super::{Cx, DatumHandle, GuestMemory, Serialize, objects};
use guest_layout::{entry::GuestCall, tags::GroupTag, view::Tags};
use live_telemetry::layout;

// engine::hs_runtime::animation::Run::start, primary channel branch. Request
// one play, leaving the unit in its current graph without a cinematic override.
const START: u32 = 0x001c_cae0;
const ONCE: u32 = 0x4001;
const EXITS: [&str; 3] = [
    "phantom_p_a01:any:any:exit",
    "phantom_p_a02:any:any:exit",
    "phantom_p_a03:any:any:exit",
];

#[derive(Clone, Copy, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(super) enum Playback {
    Unavailable,
    Refused {
        clip: &'static str,
    },
    Started {
        clip: &'static str,
        graph: u32,
        index: u16,
        frames: u16,
        observed_frame: Option<f32>,
        replaced: bool,
    },
}

fn manager(m: &dyn GuestMemory, unit: u32) -> Option<(u32, u32)> {
    let (objects::BIPED, body) = objects::get(m, DatumHandle(unit)).ok()?? else {
        return None;
    };
    let offset = m
        .u16(body.addr.checked_add(layout::OBJECT_ANIMATION_MANAGER)?)
        .ok()? as i16;
    if !layout::MANAGER_OFFSETS.contains(&offset) {
        return None;
    }
    let at = body.addr.checked_add(offset as u32)?;
    let graph = m.u32(at.checked_add(layout::MANAGER_GRAPH)?).ok()?;
    Some((at, graph))
}

fn element(index: u16) -> u32 {
    // -1 in the low word selects the current graph rather than an inherited slot.
    u32::from(index) << 16 | 0xffff
}

impl Playback {
    // The guest accepting the call and advancing the requested clip are separate
    // observations. Never seek, replay or stop a channel the unit has taken back.
    pub(super) fn observe(&mut self, m: &dyn GuestMemory, unit: u32) {
        let Self::Started {
            graph,
            index,
            frames,
            observed_frame,
            replaced,
            ..
        } = self
        else {
            return;
        };
        if *replaced {
            return;
        }
        let Some((at, current)) = manager(m, unit) else {
            *replaced = true;
            return;
        };
        let channel = at + layout::MANAGER_CHANNEL;
        if current != *graph
            || m.u32(channel + layout::CHANNEL_GRAPH).ok() != Some(*graph)
            || m.u32(channel + layout::CHANNEL_ANIMATION).ok() != Some(element(*index))
        {
            *replaced = true;
            return;
        }
        if let Ok(frame) = m.f32(channel + layout::CHANNEL_FRAME)
            && (0. ..f32::from(*frames)).contains(&frame)
        {
            *observed_frame = Some(frame);
        }
    }
}

struct Clip {
    manager: u32,
    graph: u32,
    root: u32,
    name: &'static str,
    index: u16,
    frames: u16,
}

fn select(
    m: &dyn GuestMemory,
    unit: u32,
    phantom_seat: Option<usize>,
    row: u16,
    sid: impl Fn(&str) -> Option<u32>,
) -> Option<Clip> {
    let airborne = match row {
        2 => "combat:rifle:airborne",
        3 => "combat:pistol:airborne",
        _ => return None,
    };
    let (manager, graph) = manager(m, unit)?;
    let root = Tags
        .get(m, DatumHandle(graph), GroupTag::from_chars(*b"jmad"))
        .ok()??;
    // The jmad's own animation block. A replacement/overlay is not a primary
    // clip, even when its name matches. Missing graphs leave normal AI motion.
    let count = m.i32(root.checked_add(0x2c)?).ok()?;
    let first = m.u32(root.checked_add(0x30)?).ok()?;
    if !(1..=i32::from(i16::MAX)).contains(&count) || first == 0 {
        return None;
    }
    first.checked_add(count as u32 * 0x6c)?;
    let mut exits = EXITS;
    let names = phantom_seat.into_iter().flat_map(|ordinal| {
        exits.rotate_left(ordinal % EXITS.len());
        exits
    });
    names.chain([airborne]).find_map(|name| {
        let id = sid(name)?;
        for index in 0..count as u16 {
            let at = first + u32::from(index) * 0x6c;
            if m.u32(at).ok()? == id && m.u8(at + 0x10).ok()? == 0 {
                let frames = m.u16(at + 0x14).ok()?;
                if (2..=i16::MAX as u16).contains(&frames) {
                    return Some(Clip {
                        manager,
                        graph,
                        root,
                        name,
                        index,
                        frames,
                    });
                }
            }
        }
        None
    })
}

impl Clip {
    async fn play(self, cx: &Cx, unit: u32) -> Playback {
        let pair = element(self.index);
        let refused = Playback::Refused { clip: self.name };
        let preload = GuestCall::new(engine::animation_manager::PRELOAD)
            .edx(self.root)
            .args([pair]);
        if cx.call(preload).await.is_err()
            || cx.read(|m| manager(m, unit)) != Some((self.manager, self.graph))
        {
            return refused;
        }
        let call = GuestCall::new(START).esi(self.manager).args([pair, ONCE]);
        if !cx.call(call).await.is_ok_and(|r| r.eax as u8 != 0) {
            return refused;
        }
        Playback::Started {
            clip: self.name,
            graph: self.graph,
            index: self.index,
            frames: self.frames,
            observed_frame: None,
            replaced: false,
        }
    }
}

pub(super) async fn start(cx: &Cx, unit: u32, phantom_seat: Option<usize>, row: u16) -> Playback {
    let clip = cx.read(|m| {
        select(m, unit, phantom_seat, row, |name| {
            sim_bridge::step_structure::string_id(m, name).flatten()
        })
    });
    match clip {
        Some(clip) => clip.play(cx, unit).await,
        None => Playback::Unavailable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::{
        entry::{EntryFuture, Regs, Ret, testing},
        tags::{TAG_ENTRIES_GLOBAL, TAG_INDEX_GLOBAL},
        testing::FakeGuest,
    };

    const GRAPH: u32 = 0x4567_0000;
    const ROOT: u32 = 0x9000;

    fn guest() -> (FakeGuest, u32, u32) {
        let (mut m, member, _, body, _) = super::super::tests::passenger();
        let at = body.addr + 0x600;
        let jmad = GroupTag::from_chars(*b"jmad").0;
        m.put_u16(body.addr + layout::OBJECT_ANIMATION_MANAGER, 0x600)
            .put_u32(at + layout::MANAGER_GRAPH, GRAPH)
            .put_u32(TAG_INDEX_GLOBAL, 0x6000)
            .put_u32(TAG_ENTRIES_GLOBAL, 0x7000)
            .put_u32(0x6000, 0x8000)
            .put_u32(0x6004, 1)
            .put_u32(0x6018, 1)
            .put_u32(0x7000, jmad)
            .put_u32(0x7004, GRAPH)
            .put_u32(0x7008, ROOT)
            .put_u32(0x8000, jmad)
            .put_u32(ROOT + 0x2c, 3)
            .put_u32(ROOT + 0x30, 0xa000);
        for (i, id) in [7, 11, 12].into_iter().enumerate() {
            let entry = 0xa000 + i as u32 * 0x6c;
            m.put_u32(entry, id).put_u16(entry + 0x14, 24);
        }
        (m, member.unit, at)
    }

    fn sid(name: &str) -> Option<u32> {
        match name {
            "combat:pistol:airborne" => Some(7),
            "phantom_p_a01:any:any:exit" => Some(11),
            "phantom_p_a02:any:any:exit" => Some(12),
            _ => None,
        }
    }

    #[test]
    fn a_carrier_has_no_phantom_seat_even_if_the_graph_has_exits() {
        let (m, unit, _) = guest();
        assert_eq!(select(&m, unit, None, 3, sid).unwrap().index, 0);
        assert!(select(&m, unit, None, 2, sid).is_none());
    }

    #[test]
    fn picks_individual_exits_and_skips_overlays_and_missing_clips() {
        let (mut m, unit, at) = guest();
        assert_eq!(select(&m, unit, Some(0), 2, sid).unwrap().index, 1);
        assert_eq!(select(&m, unit, Some(1), 3, sid).unwrap().index, 2);
        m.put_u8(0xa000 + 0x6c + 0x10, 1)
            .put_u16(0xa000 + 2 * 0x6c + 0x14, 0);
        assert_eq!(select(&m, unit, Some(0), 3, sid).unwrap().index, 0);
        assert!(select(&m, unit, Some(0), 2, sid).is_none());
        m.put_u32(at + layout::MANAGER_GRAPH, GRAPH ^ (1 << 16));
        assert!(select(&m, unit, Some(0), 3, sid).is_none());
    }

    #[test]
    fn preloads_and_requests_one_play_then_yields_to_the_units_next_action() {
        let (m, unit, at) = guest();
        let entry = move |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                let clip = cx.read(|m| select(m, unit, Some(0), 2, sid)).unwrap();
                let mut playback = clip.play(&cx, unit).await;
                assert!(matches!(
                    playback,
                    Playback::Started {
                        observed_frame: None,
                        ..
                    }
                ));
                cx.read(|m| playback.observe(m, unit));
                assert!(matches!(
                    playback,
                    Playback::Started {
                        observed_frame: Some(5.),
                        replaced: false,
                        ..
                    }
                ));
                cx.write(|m| m.set_u32(at + layout::CHANNEL_ANIMATION, element(0)))
                    .unwrap();
                cx.read(|m| playback.observe(m, unit));
                assert!(matches!(
                    playback,
                    Playback::Started {
                        observed_frame: Some(5.),
                        replaced: true,
                        ..
                    }
                ));
                Ok(Ret::new(0, 0))
            })
        };
        let run = testing::run(&entry, m, Regs::default(), |call, m| {
            if call.target == START {
                m.set_u32(at + layout::CHANNEL_GRAPH, GRAPH).unwrap();
                m.set_u32(at + layout::CHANNEL_ANIMATION, element(1))
                    .unwrap();
                m.set_f32(at + layout::CHANNEL_FRAME, 5.).unwrap();
            }
            Regs {
                eax: 1,
                ..Regs::default()
            }
        });
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        assert_eq!(run.calls.len(), 2);
        assert_eq!(run.calls[0].target, engine::animation_manager::PRELOAD);
        assert_eq!(run.calls[0].edx, Some(ROOT));
        assert_eq!(run.calls[0].args, [0x1ffff]);
        assert_eq!(run.calls[1].target, START);
        assert_eq!(run.calls[1].esi, Some(at));
        assert_eq!(run.calls[1].args, [0x1ffff, 0x4001]);
    }

    #[test]
    fn rechecks_the_manager_after_preload() {
        let (m, unit, at) = guest();
        let entry = move |cx: Cx| -> EntryFuture {
            Box::pin(async move {
                let clip = cx.read(|m| select(m, unit, Some(0), 2, sid)).unwrap();
                assert!(matches!(
                    clip.play(&cx, unit).await,
                    Playback::Refused { .. }
                ));
                Ok(Ret::new(0, 0))
            })
        };
        let run = testing::run(&entry, m, Regs::default(), |_, m| {
            m.set_u32(at + layout::MANAGER_GRAPH, u32::MAX).unwrap();
            Regs::default()
        });
        assert_eq!(run.result, Ok(Ret::new(0, 0)));
        assert_eq!(run.calls.len(), 1);
    }
}
