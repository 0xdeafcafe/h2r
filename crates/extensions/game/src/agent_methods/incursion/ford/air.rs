//! One unpiloted vehicle over the south ford. A transport's hover starts
//! only after the guest has acknowledged the last inbound transform.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(in super::super) enum Craft {
    Phantom,
    Pelican,
    Banshee,
}

type Current = Arc<dyn Fn() -> bool + Send + Sync>;

#[derive(Default)]
pub(super) struct Air {
    current: Option<Current>,
    #[cfg(feature = "rules")]
    flight: Option<live::Sortie>,
}

impl Air {
    pub(super) fn bind(&mut self, current: impl Fn() -> bool + Send + Sync + 'static) {
        self.current = Some(Arc::new(current));
    }

    pub(super) fn busy(&self) -> bool {
        #[cfg(feature = "rules")]
        return self.flight.is_some();
        #[cfg(not(feature = "rules"))]
        false
    }

    pub(super) fn overhead(&self) -> bool {
        #[cfg(feature = "rules")]
        return self.flight.as_ref().is_some_and(live::Sortie::overhead);
        #[cfg(not(feature = "rules"))]
        false
    }

    pub(super) fn view(&self) -> Value {
        #[cfg(feature = "rules")]
        if let Some(f) = &self.flight {
            return f.view();
        }
        json!({"phase":"idle","overhead":false})
    }

    pub(super) fn start(
        &mut self,
        m: &dyn GuestMemory,
        kind: Craft,
        ground: Point,
        tick: u64,
    ) -> Result<(), String> {
        #[cfg(feature = "rules")]
        {
            if self.busy() {
                return Err("ford aircraft already active".into());
            }
            let current = self.current.clone().ok_or("missing ford epoch")?;
            self.flight = Some(live::Sortie::new(m, current, kind, ground, tick)?);
            Ok(())
        }
        #[cfg(not(feature = "rules"))]
        {
            let _ = (m, kind, ground, tick);
            Err("ford flights require rules".into())
        }
    }

    pub(super) fn advance(
        &mut self,
        m: &dyn GuestMemory,
        calls: &Shared,
        tick: u64,
    ) -> Result<(), String> {
        #[cfg(feature = "rules")]
        if let Some(f) = &mut self.flight {
            if let Some(result) = f.advance(m, calls, tick) {
                self.flight = None;
                return result;
            }
        }
        #[cfg(not(feature = "rules"))]
        let _ = (m, calls, tick);
        Ok(())
    }
}

#[cfg(feature = "rules")]
pub(in super::super) mod live {
    use super::super::super::native::flyover::{owned, put};
    use super::*;
    use crate::{
        firefight::ship::{self, ShipPut},
        rules::world::vehicles::Flights,
    };
    use guest_layout::{
        ObjectHeader,
        entry::{Cx, GuestCall},
        object::ObjectType,
        tags::GroupTag,
        view::Tags,
    };

    const LEG: u32 = 150;
    pub(in super::super::super) const HOVER: u32 = 90;
    const CROSSING: u32 = 180;
    const EAST: Point = [1., 0., 0.];
    const SLOPE: f32 = 0.35;

    impl Craft {
        pub(in super::super::super) fn path(self) -> &'static str {
            match self {
                Self::Phantom => r"objects\vehicles\phantom\phantom",
                Self::Pelican => r"objects\vehicles\pelican\pelican",
                Self::Banshee => r"objects\vehicles\banshee\banshee",
            }
        }
    }

    fn authorize(m: &dyn GuestMemory, current: &Current) -> Result<(), String> {
        let session = agent_glue::session_view(m).settle();
        if !current() || !session.writes || !solo(m, &session) || agent_glue::remote_live_game(m) {
            return Err("ford aircraft requires the same private solo visit".into());
        }
        Ok(())
    }

    fn definition(m: &dyn GuestMemory, tag: u32) -> Result<u32, String> {
        Tags.get(m, DatumHandle(tag), GroupTag::from_chars(*b"vehi"))
            .map_err(|e| format!("ford aircraft tag: {e:?}"))?
            .filter(|&p| p != 0)
            .ok_or_else(|| "ford vehicle tag unavailable".into())
    }

    // The exported Cascade BSP triangles overlapping x=[-63,45], y=[-25,1]
    // reach z=10.361. In the central strip x=[-28,10] they reach 5.275.
    // Outside that strip the ship is already climbing. Include live trees
    // and reject any route outside the survey or above the BSP (50.62).
    #[derive(Clone, Copy)]
    pub(in super::super::super) struct Route {
        pub(in super::super::super) start: Point,
        pub(in super::super::super) hover: Point,
        pub(in super::super::super) end: Point,
    }

    impl Route {
        fn new(kind: Craft, [x, y, z]: Point, radius: f32, roof: f32) -> Result<Self, String> {
            if !(-12.0..=-6.).contains(&x)
                || !(-14.0..=-10.).contains(&y)
                || !(0.0..=3.).contains(&z)
                || !(0.0..=11.).contains(&radius)
                || !roof.is_finite()
            {
                return Err("outside surveyed ford corridor".into());
            }
            let requested = match kind {
                Craft::Phantom => 8.5,
                Craft::Pelican => 13.,
                Craft::Banshee => 34.,
            };
            let outer = if kind == Craft::Banshee {
                10.37
            } else {
                10.37 - (16. - radius) * SLOPE
            };
            let low = (z + requested).max(roof.max(5.28).max(outer) + radius + 0.5);
            let high = if kind == Craft::Banshee {
                low
            } else {
                low + 38. * SLOPE
            };
            if high + radius >= 50. {
                return Err("no overhead clearance at ford".into());
            }
            Ok(Self {
                start: [x - 38., y, high],
                hover: [x, y, low],
                end: [x + 38., y, high],
            })
        }

        fn survey(
            m: &dyn GuestMemory,
            kind: Craft,
            ground: Point,
            tag: u32,
        ) -> Result<Self, String> {
            let read = |e| format!("ford clearance: {e:?}");
            let def = definition(m, tag)?;
            let bound = m.f32(def + 4).map_err(read)?;
            let offset = m.vec3(def + 8).map_err(read)?;
            if !(bound > 0.) {
                return Err("invalid aircraft bounds".into());
            }
            let radius = bound + distance2(offset, [0.; 3]).sqrt();
            let mut roof = 0_f32;
            let pool = objects::array(m)
                .map_err(read)?
                .ok_or("missing object pool")?;
            for row in pool.live_iter_all(m).map_err(read)? {
                let (_, header) = row.map_err(read)?;
                let h = ObjectHeader::at(header.addr);
                if !matches!(
                    h.object_type(m).map_err(read)?,
                    Some(
                        ObjectType::Biped
                            | ObjectType::Vehicle
                            | ObjectType::Crate
                            | ObjectType::Scenery
                            | ObjectType::Machine
                    )
                ) {
                    continue;
                }
                let obj = h.object(m).map_err(read)?.ok_or("missing obstacle")?;
                let [x, y, z] = obj.bound_center(m).map_err(read)?;
                let r = obj.bound_radius(m).map_err(read)?;
                if ![x, y, z, r].iter().all(|v| v.is_finite()) || r < 0. {
                    return Err("invalid ford obstacle".into());
                }
                let dx = ((x - ground[0]).abs() - 38.).max(0.);
                if dx.hypot(y - ground[1]) <= radius + r {
                    let climb = if kind == Craft::Banshee {
                        0.
                    } else {
                        ((x - ground[0]).abs() - radius - r).max(0.) * SLOPE
                    };
                    roof = roof.max(z + r - climb);
                }
            }
            Self::new(kind, ground, radius, roof)
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub(in super::super::super) enum Stage {
        Launch,
        Inbound,
        Hover,
        Outbound,
        Crossing,
        Removing,
    }

    impl Route {
        // Both maps advance only on receipt of the final transform.
        pub(in super::super::super) fn leg(
            self,
            stage: Stage,
            kind: Craft,
            travel: u32,
            crossing: u32,
        ) -> Option<(Stage, [Point; 2], u32)> {
            let Self { start, hover, end } = self;
            match stage {
                Stage::Launch if kind == Craft::Banshee => {
                    Some((Stage::Crossing, [start, end], crossing))
                }
                Stage::Launch => Some((Stage::Inbound, [start, hover], travel)),
                Stage::Inbound => Some((Stage::Hover, [hover, hover], HOVER)),
                Stage::Hover => Some((Stage::Outbound, [hover, end], travel)),
                _ => None,
            }
        }
    }

    #[derive(Clone, Copy)]
    enum Action {
        Launch(Point),
        Put(ShipPut, bool),
        Remove(u32),
    }

    impl Action {
        async fn run(
            self,
            current: Current,
            tag: u32,
            cx: Cx,
            scratch: u32,
        ) -> Result<Value, RpcError> {
            cx.read(|m| authorize(m, &current)).map_err(unavailable)?;
            let id = match self {
                Self::Launch(at) => {
                    cx.read(|m| definition(m, tag)).map_err(unavailable)?;
                    let id = calls::spawn(&cx, scratch, tag, at, Some((EAST, [0., 0., 1.])))
                        .await
                        .map_err(|e| unavailable(format!("ford launch: {e:?}")))??;
                    return Ok(json!(id));
                }
                Self::Put(p, _) => p.object,
                Self::Remove(id) => id,
            };
            if !cx.read(|m| owned(m, id, tag))? {
                return Ok(Value::Null);
            }
            if let Self::Put(p, _) = self {
                put(&cx, p).await?;
            } else {
                cx.call(GuestCall::new(calls::addr::OBJECT_DELETE).args([id]))
                    .await
                    .map_err(|e| unavailable(format!("ford cleanup: {e:?}")))?;
            }
            Ok(json!(id))
        }
    }

    pub(super) struct Sortie {
        current: Current,
        kind: Craft,
        tag: u32,
        route: Route,
        stage: Stage,
        since: u64,
        flights: Flights,
        object: Option<u32>,
        pending: Option<(Action, PendingCall)>,
        on_station: bool,
        error: Option<String>,
    }

    impl Sortie {
        pub(super) fn new(
            m: &dyn GuestMemory,
            current: Current,
            kind: Craft,
            ground: Point,
            tick: u64,
        ) -> Result<Self, String> {
            authorize(m, &current)?;
            let tag = sim_bridge::tag_names::datum_of(kind.path(), *b"vehi")
                .ok_or_else(|| format!("missing ford aircraft {kind:?}"))?;
            let route = Route::survey(m, kind, ground, tag)?;
            Ok(Self {
                current,
                kind,
                tag,
                route,
                stage: Stage::Launch,
                since: tick,
                flights: Flights::default(),
                object: None,
                pending: None,
                on_station: false,
                error: None,
            })
        }

        pub(super) fn overhead(&self) -> bool {
            self.stage == Stage::Hover && self.on_station && self.error.is_none()
        }

        pub(super) fn view(&self) -> Value {
            json!({"phase":self.stage,"kind":self.kind,"object":self.object,
                "overhead":self.overhead(),"since":self.since,"hover":self.route.hover,"error":self.error})
        }

        fn next(&mut self, id: u32, tick: u64) -> Result<(), String> {
            let Some((stage, path, ticks)) = self.route.leg(self.stage, self.kind, LEG, CROSSING)
            else {
                self.stage = Stage::Removing;
                return Ok(());
            };
            self.stage = stage;
            self.since = tick;
            self.flights
                .begin(id, &path, 0, ticks)
                .map_err(|e| e.to_string())
        }

        fn check_hover(&mut self, m: &dyn GuestMemory) {
            // Physics runs between acknowledged transforms. A missed
            // sample closes the bay for this tick. Keep flying the path
            // and let Action recheck ownership before every move.
            self.on_station = self.stage == Stage::Hover
                && self.object.is_some_and(|id| {
                    matches!(owned(m, id, self.tag), Ok(true))
                        && ship::ship_position(m, id)
                            .is_some_and(|p| distance2(p, self.route.hover) < 1.)
                });
        }

        // A rejected put still owes the world a checked removal. Retain the
        // ticket until its result, including after the last guard dies.
        pub(super) fn advance(
            &mut self,
            m: &dyn GuestMemory,
            calls: &Shared,
            tick: u64,
        ) -> Option<Result<(), String>> {
            if let Some((action, ticket)) = &self.pending {
                let Some(answer) = ticket.outcome() else {
                    self.check_hover(m);
                    return None;
                };
                let action = *action;
                self.pending = None;
                match answer {
                    Err(e) if matches!(action, Action::Launch(_) | Action::Remove(_)) => {
                        return Some(Err(e.message));
                    }
                    Err(e) => self.error = Some(e.message),
                    Ok(value) if value.is_null() => {
                        return Some(Err("ford aircraft released".into()));
                    }
                    Ok(_) if matches!(action, Action::Remove(_)) => {
                        return Some(self.error.take().map_or(Ok(()), Err));
                    }
                    Ok(value) => {
                        let id = value.as_u64().expect("aircraft action returns a handle") as u32;
                        self.object = Some(id);
                        if matches!(action, Action::Launch(_) | Action::Put(_, true)) {
                            if let Err(e) = self.next(id, tick) {
                                self.error = Some(e);
                            }
                        }
                    }
                }
            }
            let action = if let Some(id) = self.object {
                self.check_hover(m);
                let elapsed = tick.saturating_sub(self.since).min(u64::from(u32::MAX)) as u32;
                let step = self.flights.step(elapsed);
                if self.error.is_none()
                    && let Some(s) = step.steps.first()
                {
                    Action::Put(
                        ShipPut {
                            object: id,
                            at: s.at,
                            forward: s.forward,
                        },
                        !step.arrived.is_empty(),
                    )
                } else {
                    self.stage = Stage::Removing;
                    Action::Remove(id)
                }
            } else {
                Action::Launch(self.route.start)
            };
            let current = self.current.clone();
            let tag = self.tag;
            match calls::submit_incursion(calls, move |cx, scratch| {
                action.run(current.clone(), tag, cx, scratch)
            }) {
                Ok(ticket) => self.pending = Some((action, ticket)),
                Err(e) if matches!(action, Action::Launch(_) | Action::Remove(_)) => {
                    return Some(Err(e));
                }
                Err(e) => self.error = Some(e),
            }
            None
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        const GROUND: Point = [-9., -12., 1.];

        fn sortie(kind: Craft) -> Sortie {
            Sortie {
                current: Arc::new(|| true),
                kind,
                tag: 7,
                route: Route::new(kind, GROUND, 3., 0.).unwrap(),
                stage: Stage::Launch,
                since: 0,
                flights: Flights::default(),
                object: Some(5),
                pending: None,
                on_station: false,
                error: None,
            }
        }

        #[test]
        fn transport_holds_the_acknowledged_position_until_departure() {
            for kind in [Craft::Phantom, Craft::Pelican] {
                let mut f = sortie(kind);
                f.next(5, 10).unwrap();
                let at = f.flights.step(LEG);
                assert_eq!(at.arrived, [5]);
                assert_eq!(at.steps[0].at, f.route.hover);
                assert!(!f.overhead());
                f.next(5, 180).unwrap(); // the final inbound put returned late
                assert!(!f.overhead());
                f.on_station = true;
                assert!(f.overhead());
                assert_eq!(f.since, 180);
                for t in 0..HOVER {
                    if t == HOVER - 15 {
                        f.check_hover(&guest_layout::testing::FakeGuest::new());
                        assert!(!f.overhead());
                        assert!(f.error.is_none());
                    }
                    let s = f.flights.step(t);
                    assert_eq!(s.steps[0].at, f.route.hover);
                    assert_eq!(s.steps[0].forward, EAST);
                    assert!(s.arrived.is_empty());
                }
                assert_eq!(f.flights.step(HOVER).arrived, [5]);
                f.next(5, 271).unwrap();
                assert!(!f.overhead());
                assert_eq!(f.flights.step(LEG).arrived, [5]);
                f.next(5, 422).unwrap();
                assert_eq!(f.stage, Stage::Removing);
            }
        }

        #[test]
        fn high_crossing_never_deploys_or_stops_at_the_ford() {
            let mut f = sortie(Craft::Banshee);
            f.next(5, 10).unwrap();
            let mid = f.flights.step(CROSSING / 2).steps[0];
            assert!(mid.at[2] > sortie(Craft::Pelican).route.start[2]);
            assert_eq!(mid.at[0], GROUND[0]);
            assert!(!f.overhead());
            assert_eq!(f.flights.step(CROSSING).arrived, [5]);
            f.next(5, 191).unwrap();
            assert_eq!(f.stage, Stage::Removing);
        }

        #[test]
        fn corridor_climbs_for_obstacles_or_refuses_the_flight() {
            assert_eq!(sortie(Craft::Phantom).route.hover[2], 9.5);
            assert_eq!(sortie(Craft::Pelican).route.hover[2], 14.);
            let high = Route::new(Craft::Phantom, GROUND, 4., 12.).unwrap();
            assert!(high.hover[2] > 16.);
            assert!(Route::new(Craft::Phantom, GROUND, 4., 40.).is_err());
            assert!(Route::new(Craft::Phantom, GROUND, f32::NAN, 1.).is_err());
            assert!(Route::new(Craft::Pelican, [-9., -25., 0.], 4., 1.).is_err());
        }
    }
}
