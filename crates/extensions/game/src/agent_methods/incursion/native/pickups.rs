//! A pair before the climb, plus the optional side room and offshore lookout.
//! Keep placement receipts through Stop so partial starts can be retired.
use super::*;
mod crossing;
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
// Reward the detour with a sighted rifle. Only use loaded kit weapons,
// and leave the post vacant if none differ from the closer pickups.
const LOOKOUT: [&str; 3] = [REWARD[1], APPROACH[2], APPROACH[0]];

#[derive(Clone, Serialize)]
pub(super) struct Pickup {
    room: bool,
    lookout: bool,
    position: Point,
    item: Option<&'static str>,
    tag: Option<u32>,
    object: Option<u32>,
    error: Option<String>,
    // Taking ammunition from another copy leaves the original rifle in
    // inventory. Remember only the local unit that reached this shelf.
    #[serde(skip)]
    visited_with_rifle: Option<u32>,
}

// Include the slung weapon, even while the player is driving. Only inspect
// the four unit slots and resolve their salted handles against this tick.
fn inventory(m: &dyn GuestMemory, local: Body) -> [Option<u32>; 4] {
    let Ok(slots) = weapon_slots(m, local.body) else {
        return [None; 4];
    };
    slots.map(|slot| {
        let id = DatumHandle::from_raw(slot)?;
        let weapon = item_body(m, id.raw(), objects::WEAPON).ok()??;
        if weapon.parent(m).ok()?.is_some_and(|p| p.raw() != local.unit) {
            return None;
        }
        weapon.definition(m).ok()?.map(|tag| tag.raw())
    })
}

fn lookout_rifle(
    candidates: impl Iterator<Item = (&'static str, u32)>,
    carried: [Option<u32>; 4],
) -> Option<(&'static str, u32)> {
    // Preserve the kit's preference order within each group. A duplicate
    // can still supply rounds when no other sighted rifle is available.
    candidates.min_by_key(|&(_, tag)| carried.contains(&Some(tag)))
}

// Only loaded weapons compete. Keep the earned drop useful even when
// the approach rack or the island already offers the preferred weapon.
fn cargo(
    gorge: bool,
    carried: [Option<u32>; 4],
    mut loaded: impl FnMut(&'static str) -> Option<u32>,
    nearby: impl Fn(u32) -> bool,
) -> Option<&'static str> {
    let mut choices = [REWARD[1], REWARD[0], APPROACH[0], APPROACH[2]];
    if gorge {
        choices.swap(0, 1);
    }
    choices.into_iter()
        .filter_map(|path| Some((path, loaded(path)?)))
        .min_by_key(|&(_, tag)| (carried.contains(&Some(tag)), nearby(tag)))
        .map(|(path, _)| path)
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
    pub(super) fn reward_weapon(&self, m: &dyn GuestMemory, player: Body) -> Option<&'static str> {
        let carried = inventory(m, player);
        let roster = self.roster();
        cargo(
            self.intent.deck[1].abs() == 48.,
            carried,
            |path| available(m, path),
            |tag| roster.pickups.iter().any(|p| p.object.is_some() && p.tag == Some(tag)),
        )
    }

    pub(super) async fn place_pickups(&self, cx: &Cx, scratch: u32) -> Result<(), String> {
        let mut used = Vec::new();
        let cache = self.binding()?.lookout_cache;
        let posts = sites(self.intent.deck, self.reward_room)
            .map(|(p, room)| (p, room, false))
            .chain(cache.map(|p| (p, false, true)));
        for (mut position, room, lookout) in posts {
            cx.read(|m| self.authorize(m, true))?;
            let start = usize::from(self.site - 1);
            let mut choices = APPROACH;
            choices.rotate_left(start);
            let mut special = REWARD;
            special.rotate_left(start % REWARD.len());
            let item = cx.read(|m| {
                let preferred: &[&'static str] = if lookout {
                    &LOOKOUT
                } else if room {
                    &special
                } else {
                    &[]
                };
                let fallback: &[&'static str] = if lookout { &[] } else { &choices };
                let mut candidates = preferred
                    .iter()
                    .chain(fallback)
                    .copied()
                    .filter_map(|path| {
                        let tag = available(m, path)?;
                        (!used.contains(&tag)).then_some((path, tag))
                    });
                if lookout {
                    let carried = body(m, None).map_or([None; 4], |p| inventory(m, p));
                    lookout_rifle(candidates, carried)
                } else {
                    candidates.next()
                }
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
                lookout,
                position,
                item: item.map(|p| p.0),
                tag: item.map(|p| p.1),
                object: result.as_ref().ok().copied(),
                error: result.err(),
                visited_with_rifle: None,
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

impl Native {
    fn lookout_guidance(
        &self,
        m: &dyn GuestMemory,
        local: Body,
    ) -> Option<crate::hud_kit::IncursionObjective> {
        let player = local.at;
        if player[1].abs() < agent_proto::hot::ISLAND_V - agent_proto::hot::ISLAND_HALF {
            return None;
        }
        let mut roster = self.job.roster();
        let pickup = roster.pickups.iter_mut().find(|p| p.lookout)?;
        let origin = 224. + 256. * f32::from(self.job.site - 1);
        let path = agent_proto::hot::lookout_path(origin, pickup.position[1].signum());
        pickup.guidance(m, local, &path)
    }
}

impl Pickup {
    fn guidance(
        &mut self,
        m: &dyn GuestMemory,
        local: Body,
        path: &[Point; 13],
    ) -> Option<crate::hud_kit::IncursionObjective> {
        let tag = self.tag?;
        let id = self.object?;
        let rifle = pickup_body(m, id, tag, objects::WEAPON).ok()?;
        let on_foot = local.body.parent(m).ok()?.is_none();
        let visited = self.visited_with_rifle.take() == Some(local.unit);
        if let Some(weapon) = rifle {
            let carried = match weapon.parent(m).ok()? {
                Some(owner) if owner.raw() != local.unit => return None,
                Some(_) => true,
                None => weapon_slots(m, local.body).ok()?.contains(&id),
            };
            if carried {
                return if on_foot { route_cue(local.at, path, None) } else { None };
            }
        }
        // A spare can disappear on contact or stay loose at full ammo.
        // A matching tag alone must never turn a player around on arrival.
        if (visited || on_foot && distance2(local.at, self.position) < 1.)
            && inventory(m, local).contains(&Some(tag))
        {
            self.visited_with_rifle = Some(local.unit);
            if !on_foot {
                return None;
            }
            return route_cue(local.at, path, None);
        }
        route_cue(local.at, path, Some((rifle?.position(m).ok()?, self.item?)))
    }
}

// Guide around the actual turns. The lower and upper flights are close in
// plan view, so project onto the sloping walk in three dimensions.
fn route_cue(
    player: Point,
    path: &[Point; 13],
    rifle: Option<(Point, &str)>,
) -> Option<crate::hud_kit::IncursionObjective> {
    let up = rifle.is_some();
    let direct = if let Some((at, item)) = rifle {
        let cue = lookout_cue(player, at, item)?;
        // A dropped weapon may be anywhere on the beach. Only lead the
        // player to the gallery while the rifle is actually there.
        if distance2(at, path[12]) > 1. || distance2(at, player) < 1. {
            return Some(cue);
        }
        Some(cue)
    } else {
        None
    };
    let mut nearest = f32::INFINITY;
    let mut progress = 0.;
    for (i, segment) in path.windows(2).enumerate() {
        let (a, b) = (segment[0], segment[1]);
        let along: f32 = (0..3).map(|k| (player[k] - a[k]) * (b[k] - a[k])).sum();
        let t = (along / distance2(a, b)).clamp(0., 1.);
        let q = std::array::from_fn(|k| a[k] + t * (b[k] - a[k]));
        let d = distance2(player, q);
        if d < nearest {
            nearest = d;
            progress = i as f32 + t;
        }
    }

    let cue = |label, at| {
        let text = if up { "Lookout cache" } else { "Back to landing" };
        Some(crate::objective_hud::incursion(text, Some(player), (label, at), None, None))
    };
    if nearest > 2.5 * 2.5 {
        return if up { cue("Lookout ramp", path[1]) } else { None };
    }
    let corners = [1, 4, 7, 10];
    if up {
        for i in corners {
            if progress < i as f32 && distance2(player, path[i]) > 0.8 * 0.8 {
                return cue("Lookout ramp", path[i]);
            }
        }
        direct
    } else {
        for i in corners.into_iter().rev() {
            if progress > i as f32 && distance2(player, path[i]) > 0.8 * 0.8 {
                return cue("Return ramp", path[i]);
            }
        }
        if progress > 0. && distance2(player, path[0]) > 1.5 * 1.5 {
            return cue("Landing", path[0]);
        }
        None
    }
}

fn lookout_cue(player: Point, at: Point, item: &str) -> Option<crate::hud_kit::IncursionObjective> {
    let label = match LOOKOUT.iter().position(|&path| path == item)? {
        0 => "Sniper rifle",
        1 => "Carbine",
        _ => "Battle rifle",
    };
    let range = distance2(player, at);
    if !(0. ..=48. * 48.).contains(&range) {
        return None;
    }
    let mut cue = crate::objective_hud::incursion("Lookout cache", Some(player), (label, at), None, None);
    // The marker is still useful at one world unit (over three metres).
    // Yield to the native Action prompt only at arm's reach.
    if range < 0.4 * 0.4 {
        cue.targets = [None; 2];
        cue.text = "";
    }
    Some(cue)
}

pub(super) fn loose_object(m: &dyn GuestMemory, id: u32, tag: u32, kind: u8) -> Result<bool, String> {
    let Some(body) = pickup_body(m, id, tag, kind)? else { return Ok(false) };
    Ok(body.parent(m).map_err(|e| format!("pickup ownership: {e:?}"))?.is_none()
        && (kind != objects::WEAPON || !local_weapon_slots(m)?.contains(&id)))
}

fn pickup_body(m: &dyn GuestMemory, id: u32, tag: u32, kind: u8) -> Result<Option<objects::Body>, String> {
    let Some(body) = item_body(m, id, kind)? else { return Ok(None) };
    let definition = body.definition(m).map_err(|e| format!("pickup ownership: {e:?}"))?;
    Ok((definition == Some(DatumHandle(tag))).then_some(body))
}

fn item_body(m: &dyn GuestMemory, id: u32, kind: u8) -> Result<Option<objects::Body>, String> {
    let read = |e| format!("pickup ownership: {e:?}");
    let pool = objects::array(m)
        .map_err(read)?
        .ok_or("missing pickup pool")?;
    let Some(header) = pool.get(m, DatumHandle(id)).map_err(read)? else {
        return Ok(None);
    };
    // OBJECT_DELETE schedules the second finalize pass. The salted slot
    // still exists until then and must not be queued for deletion twice.
    if guest_layout::ObjectHeader::at(header.addr).flags(m).map_err(read)? & guest_layout::object::header::DELETE != 0
        || header.kind(m).map_err(read)? != kind
    {
        return Ok(None);
    }
    let addr = header.body(m).map_err(read)?;
    if addr == 0 {
        return Err("missing pickup body".into());
    }
    Ok(Some(objects::Body::at(addr)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::{Datum, Unit, global, testing::FakeGuest, view::fake};

    #[test]
    fn earned_cargo_prefers_a_missing_weapon_over_shelf_and_inventory_duplicates() {
        let kit = [REWARD[1], REWARD[0], APPROACH[0], APPROACH[2]];
        let loaded = |name| kit.iter().position(|&p| p == name).map(|i| i as u32);
        let empty = [None; 4];
        assert_eq!(cargo(false, empty, loaded, |_| false), Some(REWARD[1]));
        assert_eq!(cargo(true, empty, loaded, |_| false), Some(REWARD[0]));
        let carried = [Some(2), None, Some(0), None];
        assert_eq!(cargo(false, carried, loaded, |tag| tag == 1), Some(APPROACH[2]));
        assert_eq!(cargo(false, carried, loaded, |_| true), Some(REWARD[0]));
        let only_br = |p| (p == APPROACH[0]).then_some(2);
        assert_eq!(cargo(true, carried, only_br, |_| true), Some(APPROACH[0]));
        assert_eq!(cargo(false, empty, |_| None, |_| false), None);
    }

    fn rifle(m: &mut FakeGuest, tag: u32, at: Point, owner: Option<u32>) -> u32 {
        let pool = objects::array(m).unwrap().unwrap();
        let (id, header) = fake::push(m, &pool);
        let addr = 0x3_0000 + 0x1000 * u32::from(id.index());
        header.set_kind(m, objects::WEAPON).unwrap();
        header.set_body(m, addr).unwrap();
        m.map(addr, 0x400);
        let w = objects::Body::at(addr);
        w.set_definition(m, Some(DatumHandle(tag))).unwrap();
        w.set_parent(m, owner.map(DatumHandle)).unwrap();
        w.set_position(m, at).unwrap();
        id.raw()
    }

    #[test]
    fn lookout_prefers_an_uncarried_rifle_but_keeps_ammo_as_a_fallback() {
        let rifles = [(LOOKOUT[0], 10), (LOOKOUT[1], 11), (LOOKOUT[2], 12)];
        let carried = [Some(10), None, Some(11), None];
        assert_eq!(lookout_rifle(rifles.into_iter(), [None; 4]), Some(rifles[0]));
        assert_eq!(lookout_rifle(rifles.into_iter(), carried), Some(rifles[2]));
        assert_eq!(lookout_rifle(rifles.into_iter().take(2), carried), Some(rifles[0]));
        assert_eq!(lookout_rifle(std::iter::empty(), carried), None);
    }

    #[test]
    fn slung_rifle_counts_for_selection_cleanup_and_the_descent() {
        let (mut m, human, _) = super::super::super::tests::roster(None);
        let mut local = body(&m, None).unwrap();
        let unit = Unit::at(human.addr);
        let path = agent_proto::hot::lookout_path(480., 1.);
        local.at = path[8];
        let tag = 0xe2f1_017d;
        let held = rifle(&mut m, 10, local.at, Some(local.unit));
        let slung = rifle(&mut m, tag, path[12], None);
        let mut slots = [Datum(held), Datum(slung), Datum::NONE, Datum::NONE];
        unit.set(&mut m, Unit::WEAPONS, slots).unwrap();
        let choices = [(LOOKOUT[0], 10), (LOOKOUT[2], tag)];
        let carried = inventory(&m, local);
        assert_eq!(carried, [Some(10), Some(tag), None, None]);
        assert_eq!(lookout_rifle(choices.into_iter(), carried), Some(choices[0]));
        assert!(!loose(&m, slung, tag).unwrap());
        let mut pickup = Pickup {
            room: false, lookout: true, position: path[12], item: Some(LOOKOUT[2]),
            tag: Some(tag), object: Some(slung), error: None, visited_with_rifle: None,
        };
        let target = |cue: crate::hud_kit::IncursionObjective| cue.targets[0].unwrap().at;
        assert_eq!(target(pickup.guidance(&m, local, &path).unwrap()), path[7]);

        let (_, weapon) = objects::get(&m, DatumHandle(slung)).unwrap().unwrap();
        weapon.set_parent(&mut m, Some(DatumHandle(local.unit + 1))).unwrap();
        assert_eq!(inventory(&m, local)[1], None);
        assert!(pickup.guidance(&m, local, &path).is_none());
        assert!(!loose(&m, slung, tag).unwrap());

        // Same slot index, different generation. The actual rifle is loose.
        weapon.set_parent(&mut m, None).unwrap();
        slots[1] = Datum(slung ^ 0x1_0000);
        unit.set(&mut m, Unit::WEAPONS, slots).unwrap();
        assert_eq!(inventory(&m, local)[1], None);
        assert!(loose(&m, slung, tag).unwrap());
        assert_eq!(target(pickup.guidance(&m, local, &path).unwrap()), path[10]);
    }

    #[test]
    fn spare_rifle_guides_its_owner_down_after_the_shelf_even_if_consumed() {
        let (mut m, _, _) = super::super::super::tests::roster(None);
        let pool = objects::array(&m).unwrap().unwrap();
        let path = agent_proto::hot::lookout_path(480., -1.);
        let tag = 0x9000_0005;
        let mut local = body(&m, None).unwrap();
        local.at = path[0];
        let carried = rifle(&mut m, tag, path[12], Some(local.unit));
        let spare = rifle(&mut m, tag, path[12], None);
        let mut slots = [Datum::NONE; 4];
        slots[3] = Datum(carried);
        Unit::at(local.body.addr).set(&mut m, Unit::WEAPONS, slots).unwrap();
        assert_eq!(inventory(&m, local), [None, None, None, Some(tag)]);
        let mut pickup = Pickup {
            room: false, lookout: true, position: path[12], item: Some(LOOKOUT[0]),
            tag: Some(tag), object: Some(spare), error: None, visited_with_rifle: None,
        };
        let target = |cue: crate::hud_kit::IncursionObjective| cue.targets[0].unwrap().at;
        assert_eq!(target(pickup.guidance(&m, local, &path).unwrap()), path[1]);
        local.at = path[12];
        let mut consumed = pickup.clone();
        assert_eq!(target(pickup.guidance(&m, local, &path).unwrap()), path[10]);
        local.at = path[0];
        // A full-ammo spare still on the shelf must not send us back up.
        assert!(pickup.guidance(&m, local, &path).is_none());
        assert!(pickup.guidance(&m, local, &path).is_none());
        local.at = path[12];
        assert!(!loose(&m, carried, tag).unwrap());
        assert!(loose(&m, spare, tag).unwrap());
        pool.array.delete(&mut m, DatumHandle(spare)).unwrap();
        assert_eq!(target(consumed.guidance(&m, local, &path).unwrap()), path[10]);
        local.at = path[8];
        assert_eq!(target(consumed.guidance(&m, local, &path).unwrap()), path[7]);
        local.unit += 1;
        assert!(consumed.guidance(&m, local, &path).is_none());
        assert_eq!(inventory(&m, local), [None; 4]);
    }

    #[test]
    fn lookout_markers_follow_each_flight_and_release_on_the_saddle() {
        for side in [-1., 1.] {
            for x in [224., 480., 736., 992.] {
                let path = agent_proto::hot::lookout_path(x, side);
                let rifle = Some((path[12], LOOKOUT[0]));
                let target = |p, weapon| {
                    route_cue(p, &path, weapon).unwrap().targets[0].as_ref().unwrap().at
                };
                for (from, to) in [(0, 1), (1, 4), (3, 4), (4, 7), (6, 7), (7, 10), (9, 10), (10, 12)] {
                    assert_eq!(target(path[from], rifle), path[to], "climb {from}");
                }
                for (from, to) in [(12, 10), (10, 7), (8, 7), (7, 4), (5, 4), (4, 1), (2, 1), (1, 0)] {
                    assert_eq!(target(path[from], None), path[to], "descent {from}");
                }
                assert!(route_cue(path[12], &path, rifle).unwrap().targets[0].is_none());
                assert!(route_cue(path[0], &path, None).is_none());
                let mut beach = path[0];
                beach[1] -= side * 12.;
                assert!(route_cue(beach, &path, None).is_none());
                assert_eq!(target(beach, rifle), path[1]);
                let dropped = Some((beach, LOOKOUT[0]));
                assert_eq!(target(path[0], dropped), beach);
            }
        }
    }

    #[test]
    fn lookout_cache_marks_only_the_local_rifle_and_yields_to_pickup() {
        for side in [-1., 1.] {
            let at = [614.5, side * 395.3, 11.4];
            assert!(lookout_cue([608., side * 56., 4.], at, LOOKOUT[0]).is_none());
            assert!(lookout_cue(at, at, APPROACH[3]).is_none());
            for item in LOOKOUT {
                let cue = lookout_cue([608., side * 381., 2.5], at, item).unwrap();
                assert_eq!(cue.targets[0].as_ref().unwrap().at, at);
                let approach = lookout_cue([615.25, side * 394.95, 11.41], at, item).unwrap();
                assert!(approach.targets[0].is_some());
                let reach = lookout_cue([614.53, side * 395.21, 11.41], at, item).unwrap();
                assert!(reach.targets[0].is_none());
                let close = lookout_cue(at, at, item).unwrap();
                assert!(close.targets.iter().all(Option::is_none));
            }
        }
    }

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
        assert!(loose(&m, id.raw(), tag).is_err());
        let seats = fake::datums::<players::Player>(&mut m, 0x5_0000, 1);
        m.put_u32(global::PLAYERS.base, seats.array.addr);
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
