//! A relay owns its flag even when a player carries it off the flight.
//! Keep the salted receipt until both registration and deletion are settled.
use super::*;
use crate::{
    firefight::guest,
    rules::{objectives, world},
};
use engine::objectives::{OBJECTIVE_MAX, Registered};
use guest_layout::{DatumHandle, MemFault, entry::GuestCall, points};

const FLAG: &str = r"objects\weapons\multiplayer\flag\flag";

#[derive(Clone, Serialize)]
pub(super) struct Flag {
    position: Point,
    team: u8,
    tag: Option<u32>,
    object: Option<u32>,
    carrier: Option<u8>,
    fallback: Option<String>,
    retired: bool,
}

fn read(e: MemFault) -> String {
    format!("relay flag read: {e:?}")
}

impl Flag {
    pub(super) fn planned(p: &Plan, home: u8) -> Option<Self> {
        if !p.optional_challenge() || p.sequence != Sequence::Relay {
            return None;
        }
        Some(Self {
            position: p.intel?,
            team: if home == 0 { 1 } else { 0 },
            tag: None,
            object: None,
            carrier: None,
            fallback: None,
            retired: false,
        })
    }

    fn active(&self) -> Option<u32> {
        self.object.filter(|_| !self.retired)
    }

    // A reused pool slot does not belong to this visit. A matching salted
    // slot with a changed definition must be investigated before deleting it.
    fn live(&self, m: &dyn GuestMemory, id: u32) -> Result<Option<objects::Body>, String> {
        let pool = objects::array(m)
            .map_err(read)?
            .ok_or("missing relay object pool")?;
        let Some(header) = pool.get(m, DatumHandle(id)).map_err(read)? else {
            return Ok(None);
        };
        if guest_layout::ObjectHeader::at(header.addr)
            .flags(m)
            .map_err(read)?
            & guest_layout::object::header::DELETE
            != 0
        {
            return Ok(None);
        }
        let addr = header.body(m).map_err(read)?;
        if header.kind(m).map_err(read)? != objects::WEAPON || addr == 0 {
            return Err("relay flag object changed".into());
        }
        let body = objects::Body::at(addr);
        if body.definition(m).map_err(read)?.map(|t| t.raw()) != self.tag {
            return Err("relay flag definition changed".into());
        }
        Ok(Some(body))
    }

    fn record(&self, m: &dyn GuestMemory, id: u32) -> Result<Option<Registered>, String> {
        let mut records = objectives::records(m)
            .map_err(read)?
            .into_iter()
            .filter(|r| r.object.raw() == id);
        let row = records.next();
        if row.is_some_and(|r| r.designator != i16::from(self.team)) || records.next().is_some() {
            return Err("relay flag registration changed".into());
        }
        Ok(row)
    }

    fn sample(&mut self, m: &dyn GuestMemory) -> Result<Option<(Option<u8>, Point)>, String> {
        let Some(id) = self.active() else {
            return Ok(None);
        };
        let item = self.live(m, id)?.ok_or("lost relay flag")?;
        let record = self.record(m, id)?.ok_or("lost relay flag registration")?;
        // Never credit a stale roster slot after a death or a respawn.
        self.carrier = match (record.player, record.unit, item.parent(m).map_err(read)?) {
            (Some(p), Some(u), Some(parent)) if u == parent && p.index() < 16 => {
                let seats = players::array(m)
                    .map_err(read)?
                    .ok_or("missing relay player pool")?;
                match seats.get(m, p).map_err(read)? {
                    Some(seat)
                        if seat.listed(m).map_err(read)?
                            && seat.unit(m).map_err(read)? == Some(u) =>
                    {
                        Some(p.index() as u8)
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        self.position =
            world::objects::position(m, None, id).ok_or("missing relay flag position")?;
        Ok(Some((self.carrier, self.position)))
    }
}

impl Job {
    pub(super) async fn place_flag(&self, cx: &Cx, scratch: u32) -> Result<(), String> {
        let Some(mut flag) = self.roster().flag.clone() else {
            return Ok(());
        };
        cx.read(|m| self.authorize(m, true))?;
        let result = async {
            if !crate::rules::feature::installed() {
                return Err(crate::rules::feature::OFF.to_owned());
            }
            let tag = cx.read(|m| {
                if m.u32(points::GAME_ENGINE.base).map_err(read)? == 0 {
                    return Err("no game engine for flag registration".to_string());
                }
                if objectives::records(m).map_err(read)?.len() >= OBJECTIVE_MAX as usize {
                    return Err("objective registry full".to_string());
                }
                pickups::available(m, FLAG).ok_or_else(|| format!("missing live tag {FLAG}"))
            })?;
            flag.tag = Some(tag);
            let [x, y, z] = flag.position;
            let floor = guest::ground(cx, scratch, [x, y], z + 0.25, z - 0.25)
                .await
                .map_err(|e| e.to_string())?
                .filter(|floor| (floor - z).abs() <= 0.125)
                .ok_or("missing relay flag floor")?;
            flag.position[2] = floor + 0.08;
            cx.read(|m| {
                self.authorize(m, true)?;
                clear_post(m, flag.position)
            })?;
            // Split rules::objectives::spawn at object_new. Even a failed
            // registration or enrolment must leave Stop an ownership receipt.
            let id = calls::spawn(cx, scratch, tag, flag.position, None)
                .await
                .map_err(|e| format!("relay flag spawn: {e:?}"))?
                .map_err(|e| e.message)?;
            flag.object = Some(id);
            self.roster().flag = Some(flag.clone());
            cx.call(
                GuestCall::new(points::OBJECTIVE_REGISTER.base).args([id, u32::from(flag.team)]),
            )
            .await
            .map_err(|e| format!("register relay flag: {e:?}"))?;
            cx.read(|m| flag.record(m, id))?
                .ok_or("flag registration refused")?;
            cx.call(GuestCall::new(points::SIM_ENROLL_OBJECT.base).args([id]))
                .await
                .map_err(|e| format!("enrol relay flag: {e:?}"))?;
            objectives::remember_made(id, flag.position);
            Ok::<_, String>(())
        }
        .await;
        if let Err(reason) = result {
            // Legacy intel becomes playable only after a partial spawn has
            // been cleared. Retain the receipt on a failed cleanup for Stop.
            flag.fallback = Some(reason);
            self.roster().flag = Some(flag);
            self.erase_flag(cx).await?;
            cx.read(|m| self.authorize(m, true))?;
        }
        Ok(())
    }

    pub(super) async fn erase_flag(&self, cx: &Cx) -> Result<(), String> {
        let Some(mut flag) = self.roster().flag.clone() else {
            return Ok(());
        };
        flag.erase(cx, |m| self.authorize(m, false)).await?;
        self.roster().flag = Some(flag);
        Ok(())
    }
}

impl Flag {
    async fn erase(
        &mut self,
        cx: &Cx,
        authorize: impl Fn(&dyn GuestMemory) -> Result<(), String>,
    ) -> Result<(), String> {
        let Some(id) = self.active() else {
            return Ok(());
        };
        let state = |m: &dyn GuestMemory| -> Result<_, String> {
            authorize(m)?;
            Ok((self.live(m, id)?.is_some(), self.record(m, id)?.is_some()))
        };
        match cx.read(&state)? {
            (true, _) => objectives::delete(cx, id)
                .await
                .map_err(|e| e.to_string())?,
            // The engine may have already scheduled deletion. Unregister
            // only our exact salted record and never delete a second time.
            (false, true) => {
                cx.call(GuestCall::new(points::OBJECTIVE_UNREGISTER.base).eax(id))
                    .await
                    .map_err(|e| format!("unregister relay flag: {e:?}"))?;
            }
            (false, false) => {}
        }
        if cx.read(state)? != (false, false) {
            return Err(format!("relay flag {id:#x} still present"));
        }
        self.retired = true;
        self.carrier = None;
        Ok(())
    }
}

impl Native {
    pub fn flag(&self, m: &dyn GuestMemory) -> Result<Option<(Option<u8>, Point)>, String> {
        let mut roster = self.job.roster();
        match &mut roster.flag {
            Some(flag) => flag.sample(m),
            None => Ok(None),
        }
    }

    pub fn finish_flag(&mut self, calls: &Shared) -> Result<(), String> {
        if self
            .job
            .roster()
            .flag
            .as_ref()
            .and_then(Flag::active)
            .is_none()
        {
            return Ok(());
        }
        if let Some(ticket) = &self.pending {
            return match ticket.work {
                Work::FinishFlag | Work::Erase => Ok(()),
                _ => Err("cannot deliver flag during placement".into()),
            };
        }
        self.pending = Some(Self::queue(calls, self.job.clone(), Work::FinishFlag)?);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::objectives as registry;
    use guest_layout::{
        entry::{EntryFuture, Regs, Ret, testing},
        testing::FakeGuest,
        view::fake,
    };

    const ENGINE: u32 = 0x3_0000;
    const ROW: u32 = ENGINE + registry::OBJECTIVES;
    const TAG: u32 = 0x9000_0001;

    fn fixture() -> (FakeGuest, Flag, objects::Header, objects::Body) {
        let mut m = FakeGuest::new();
        let objects = fake::datums::<objects::Header>(&mut m, 0x1_0000, 4);
        m.put_u32(points::OBJECTS.base, objects.array.addr);
        let (id, header) = fake::push(&mut m, &objects);
        let item = objects::Body::at(0x2_0000);
        m.map(item.addr, 0x400);
        header.set_kind(&mut m, objects::WEAPON).unwrap();
        header.set_body(&mut m, item.addr).unwrap();
        item.set_definition(&mut m, Some(DatumHandle(TAG))).unwrap();
        item.set_parent(&mut m, None).unwrap();
        item.set_position(&mut m, [1., 2., 3.]).unwrap();
        m.put_u32(points::GAME_ENGINE.base, ENGINE)
            .put_u32(ENGINE + registry::OBJECTIVE_COUNT, 1)
            .put_u32(ROW + registry::RECORD_OBJECT, id.raw())
            .put_u16(ROW + registry::RECORD_TEAM, 1)
            .put_u32(ROW + registry::RECORD_UNIT, u32::MAX)
            .put_u32(ROW + registry::RECORD_PLAYER, u32::MAX);
        let flag = Flag {
            position: [1., 2., 3.],
            team: 1,
            tag: Some(TAG),
            object: Some(id.raw()),
            carrier: None,
            fallback: None,
            retired: false,
        };
        (m, flag, header, item)
    }

    #[test]
    fn registry_and_live_attachment_agree_on_carry_and_drop() {
        let (mut m, mut flag, _, item) = fixture();
        assert_eq!(flag.sample(&m).unwrap(), Some((None, [1., 2., 3.])));
        let seats = fake::datums::<players::Player>(&mut m, 0x4_0000, 4);
        m.put_u32(points::PLAYERS.base, seats.array.addr);
        let (player, seat) = fake::push(&mut m, &seats);
        let pool = objects::array(&m).unwrap().unwrap();
        let (unit, header) = fake::push(&mut m, &pool);
        let actor = objects::Body::at(0x5_0000);
        m.map(actor.addr, 0x400);
        header.set_body(&mut m, actor.addr).unwrap();
        actor.set_position(&mut m, [8., 7., 6.]).unwrap();
        actor.set_parent(&mut m, None).unwrap();
        seat.set_unit(&mut m, Some(unit)).unwrap();
        item.set_parent(&mut m, Some(unit)).unwrap();
        m.put_u32(ROW + registry::RECORD_UNIT, unit.raw())
            .put_u32(ROW + registry::RECORD_PLAYER, player.raw());
        assert_eq!(flag.sample(&m).unwrap(), Some((Some(0), [8., 7., 6.])));
        // A reused player slot does not inherit the previous carrier's credit.
        m.put_u32(ROW + registry::RECORD_PLAYER, player.raw() ^ 0x10000);
        assert_eq!(flag.sample(&m).unwrap(), Some((None, [8., 7., 6.])));
        item.set_parent(&mut m, None).unwrap();
        item.set_position(&mut m, [9., 7., 6.]).unwrap();
        m.put_u32(ROW + registry::RECORD_UNIT, u32::MAX)
            .put_u32(ROW + registry::RECORD_PLAYER, u32::MAX);
        assert_eq!(flag.sample(&m).unwrap(), Some((None, [9., 7., 6.])));
    }

    #[test]
    fn missing_receipts_allow_legacy_intel_but_lost_live_flags_never_do() {
        let (mut m, mut flag, _, item) = fixture();
        m.put_u32(ENGINE + registry::OBJECTIVE_COUNT, 0);
        assert!(flag.sample(&m).is_err());
        m.put_u32(ENGINE + registry::OBJECTIVE_COUNT, 1);
        m.put_u16(ROW + registry::RECORD_TEAM, 2);
        assert!(flag.sample(&m).is_err());
        m.put_u16(ROW + registry::RECORD_TEAM, 1);
        item.set_definition(&mut m, Some(DatumHandle(TAG + 1)))
            .unwrap();
        assert!(flag.sample(&m).is_err());
        flag.object = None;
        flag.fallback = Some("missing live tag".into());
        assert_eq!(flag.sample(&m).unwrap(), None);
        assert_eq!(json!(flag)["fallback"], "missing live tag");
    }

    #[test]
    fn cleanup_unregisters_before_delete_and_survives_partial_spawns_and_retries() {
        for (registered, deleting) in [(true, false), (false, false), (true, true), (false, true)] {
            let (mut m, flag, header, _) = fixture();
            let id = flag.object.unwrap();
            let flags = header.addr + guest_layout::ObjectHeader::FLAGS.offset;
            let delete = guest_layout::object::header::DELETE;
            if deleting {
                m.put_u8(flags, delete);
            }
            if !registered {
                m.put_u32(ENGINE + registry::OBJECTIVE_COUNT, 0);
            }
            let entry = move |cx: Cx| -> EntryFuture {
                let mut flag = flag.clone();
                Box::pin(async move {
                    assert!(
                        flag.erase(&cx, |_| Err("stale epoch".into()))
                            .await
                            .is_err()
                    );
                    assert!(flag.active().is_some());
                    flag.erase(&cx, |_| Ok(())).await.unwrap();
                    assert!(flag.retired && flag.active().is_none());
                    flag.erase(&cx, |_| panic!("already retired"))
                        .await
                        .unwrap();
                    Ok(Ret::new(0, 0))
                })
            };
            let run = testing::run(&entry, m, Regs::default(), |call, m| {
                match call.target {
                    t if t == points::OBJECTIVE_UNREGISTER.base => {
                        m.set_u32(ENGINE + registry::OBJECTIVE_COUNT, 0).unwrap()
                    }
                    calls::addr::OBJECT_DELETE => m.write(flags, &[delete]).unwrap(),
                    _ => panic!("unexpected flag cleanup call"),
                }
                Regs::default()
            });
            assert_eq!(run.result, Ok(Ret::new(0, 0)));
            let mut expected = Vec::new();
            if registered {
                expected.push(GuestCall::new(points::OBJECTIVE_UNREGISTER.base).eax(id));
            }
            if !deleting {
                expected.push(GuestCall::new(calls::addr::OBJECT_DELETE).args([id]));
            }
            assert_eq!(run.calls, expected);
        }
    }
}
