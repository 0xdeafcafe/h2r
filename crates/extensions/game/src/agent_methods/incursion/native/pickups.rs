//! A pair on the level strip before the climb, plus the optional side room.
//! Keep placement receipts through Stop so partial starts can be retired.
use super::*;
use crate::firefight::guest;
use guest_layout::{DatumHandle, entry::GuestCall, tags::GroupTag, view::Tags};

const APPROACH: [&str; 6] = [
    r"objects\weapons\rifle\battle_rifle\battle_rifle",
    r"objects\weapons\rifle\plasma_rifle\plasma_rifle",
    r"objects\weapons\rifle\covenant_carbine\covenant_carbine",
    r"objects\weapons\pistol\needler\needler",
    r"objects\weapons\pistol\plasma_pistol\plasma_pistol",
    r"objects\weapons\rifle\smg\smg",
];
const REWARD: [&str; 3] = [
    r"objects\weapons\rifle\shotgun\shotgun",
    r"objects\weapons\rifle\sniper_rifle\sniper_rifle",
    r"objects\weapons\rifle\brute_plasma_rifle\brute_plasma_rifle",
];

#[derive(Clone, Serialize)]
pub(super) struct Pickup {
    room: bool,
    position: Point,
    item: Option<&'static str>,
    tag: Option<u32>,
    object: Option<u32>,
    error: Option<String>,
}

fn sites([x, y, _]: Point, room: bool) -> impl Iterator<Item = (Point, bool)> {
    // The pair moves with the strip. The side room stays on the main road.
    let (turn, floor, _) = profile(y as i32).expect("checked native flight");
    let origin = x - (turn + 52.);
    [
        ([x - 49.5, y - 0.3, floor], false),
        ([x - 47.5, y + 0.3, floor], false),
    ]
    .into_iter()
    .chain(room.then_some(([origin + 140., y.signum() * 21., 4.03], true)))
}

pub(super) fn available(m: &dyn GuestMemory, path: &str) -> Option<u32> {
    let tag = sim_bridge::tag_names::datum_of(path, *b"weap")?;
    let root = Tags
        .get(m, DatumHandle(tag), GroupTag::from_chars(*b"weap"))
        .ok()??;
    (root != 0).then_some(tag)
}

impl Job {
    pub(super) async fn place_pickups(&self, cx: &Cx, scratch: u32) -> Result<(), String> {
        let mut used = Vec::new();
        for (mut position, room) in sites(self.intent.deck, self.reward_room) {
            cx.read(|m| self.authorize(m, true))?;
            let start = usize::from(self.site - 1);
            let mut choices = APPROACH;
            choices.rotate_left(start);
            let mut special = REWARD;
            special.rotate_left(start % REWARD.len());
            let item = cx.read(|m| {
                room.then_some(special)
                    .into_iter()
                    .flatten()
                    .chain(choices)
                    .find_map(|path| {
                        let tag = available(m, path)?;
                        (!used.contains(&tag)).then_some((path, tag))
                    })
            });
            let result = async {
                let (_, tag) = item.ok_or("no distinct pickup tag")?;
                let [x, y, z] = position;
                let ground = guest::ground(cx, scratch, [x, y], z + 0.25, z - 0.25)
                    .await
                    .map_err(|e| e.to_string())?
                    .filter(|floor| (floor - z).abs() <= 0.125)
                    .ok_or("missing pickup floor")?;
                position[2] = ground + 0.08;
                cx.read(|m| clear_post(m, position))?;
                calls::spawn(cx, scratch, tag, position, None)
                    .await
                    .map_err(|e| format!("pickup spawn: {e:?}"))?
                    .map_err(|e| e.message)
            }
            .await;
            if let (Ok(_), Some((_, tag))) = (&result, item) {
                used.push(tag);
            }
            // Optional equipment never gates an otherwise playable crossing.
            self.roster().pickups.push(Pickup {
                room,
                position,
                item: item.map(|p| p.0),
                tag: item.map(|p| p.1),
                object: result.as_ref().ok().copied(),
                error: result.err(),
            });
        }
        Ok(())
    }

    pub(super) async fn erase_pickups(&self, cx: &Cx) -> Result<(), String> {
        let mut receipts = self.roster().reserve.supplies.clone();
        receipts.extend(self.roster().pickups.iter().filter_map(|pickup| {
            Some((pickup.object?, pickup.tag?, objects::WEAPON))
        }));
        for (id, tag, kind) in receipts {
            let check = |m: &dyn GuestMemory| {
                self.authorize(m, false)?;
                loose_object(m, id, tag, kind)
            };
            if cx.read(check)? {
                cx.call(GuestCall::new(calls::addr::OBJECT_DELETE).args([id]))
                    .await
                    .map_err(|e| format!("pickup cleanup: {e:?}"))?;
                if cx.read(check)? {
                    return Err(format!("pickup {id:#x} still present"));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
fn loose(m: &dyn GuestMemory, id: u32, tag: u32) -> Result<bool, String> {
    loose_object(m, id, tag, objects::WEAPON)
}

pub(super) fn loose_object(m: &dyn GuestMemory, id: u32, tag: u32, kind: u8) -> Result<bool, String> {
    let read = |e| format!("pickup ownership: {e:?}");
    let pool = objects::array(m)
        .map_err(read)?
        .ok_or("missing pickup pool")?;
    let Some(header) = pool.get(m, DatumHandle(id)).map_err(read)? else {
        return Ok(false);
    };
    // OBJECT_DELETE schedules the second finalize pass. The salted slot
    // still exists until then and must not be queued for deletion twice.
    if guest_layout::ObjectHeader::at(header.addr).flags(m).map_err(read)? & guest_layout::object::header::DELETE != 0
        || header.kind(m).map_err(read)? != kind
    {
        return Ok(false);
    }
    let addr = header.body(m).map_err(read)?;
    if addr == 0 {
        return Err("missing pickup body".into());
    }
    let body = objects::Body::at(addr);
    Ok(body.definition(m).map_err(read)? == Some(DatumHandle(tag))
        && body.parent(m).map_err(read)?.is_none())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::{global, testing::FakeGuest, view::fake};

    #[test]
    fn approach_stays_inside_level_strip_and_only_room_runs_get_a_third_site() {
        for index in 0..4 {
            let x = 224. + 256. * index as f32;
            for offset in agent::hot::region::OFFSETS {
                let (turn, floor, rise) = profile(offset).unwrap();
                let y = offset as f32;
                let deck = [x + turn + 52., y, floor + rise];
                let pair = sites(deck, false).collect::<Vec<_>>();
                assert_eq!(pair.len(), 2);
                for &([px, py, z], room) in &pair {
                    assert!(!room && (2.0..6.).contains(&(px - x - turn)));
                    assert!((py - y).abs() < 0.6 && z == floor);
                }
                let all = sites(deck, true).collect::<Vec<_>>();
                assert_eq!(&all[..2], &pair);
                assert_eq!(all[2], ([x + 140., y.signum() * 21., 4.03], true));
            }
        }
    }

    #[test]
    fn cleanup_requires_the_same_unattached_item() {
        let mut m = FakeGuest::new();
        let pool = fake::datums::<objects::Header>(&mut m, 0x1_0000, 1);
        m.put_u32(global::OBJECTS.base, pool.array.addr);
        let (id, header) = fake::push(&mut m, &pool);
        header.set_kind(&mut m, objects::WEAPON).unwrap();
        let tag = 0x9000_0001;
        header.set_body(&mut m, 0).unwrap();
        assert!(loose(&m, id.raw(), tag).is_err());
        let body = objects::Body::at(0x2_0000);
        m.map(body.addr, 0x400);
        header.set_body(&mut m, body.addr).unwrap();
        body.set_definition(&mut m, Some(DatumHandle(tag))).unwrap();
        body.set_parent(&mut m, None).unwrap();
        assert!(loose(&m, id.raw(), tag).unwrap());
        let crate_kind = guest_layout::object::ObjectType::Crate as u8;
        assert!(!loose_object(&m, id.raw(), tag, crate_kind).unwrap());
        header.set_kind(&mut m, crate_kind).unwrap();
        assert!(loose_object(&m, id.raw(), tag, crate_kind).unwrap());
        assert!(!loose(&m, id.raw(), tag).unwrap());
        header.set_kind(&mut m, objects::WEAPON).unwrap();
        let flags = header.addr + guest_layout::ObjectHeader::FLAGS.offset;
        m.put_u8(flags, guest_layout::object::header::DELETE);
        assert!(!loose(&m, id.raw(), tag).unwrap());
        m.put_u8(flags, 0);
        assert!(!loose(&m, id.raw(), tag + 1).unwrap());
        body.set_parent(&mut m, Some(DatumHandle(0x9000_0002)))
            .unwrap();
        assert!(!loose(&m, id.raw(), tag).unwrap());
        body.set_parent(&mut m, None).unwrap();
        pool.array.delete(&mut m, id).unwrap();
        let (next, reused) = fake::push(&mut m, &pool);
        reused.set_kind(&mut m, objects::WEAPON).unwrap();
        reused.set_body(&mut m, body.addr).unwrap();
        assert!(loose(&m, next.raw(), tag).unwrap());
        assert!(!loose(&m, id.raw(), tag).unwrap());
    }
}
