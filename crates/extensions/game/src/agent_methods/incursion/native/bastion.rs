//! Optional field equipment belongs to one garrison. The lookout watches
//! the fork, supplies flank the climb, and one existing guard covers it.
use super::*;
use crate::firefight::guest;
use guest_layout::{DatumHandle, Unit, entry::GuestCall, object::ObjectType, points};

const CRATE: &str = r"objects\gear\covenant\military\crate_space\crate_space";
const TURRET: &str = r"objects\vehicles\c_turret_ap\c_turret_ap";
const BASE: &str =
    r"scenarios\objects\covenant\military\cov_watchtower\cov_watchtower_base\cov_watchtower_base";
const POD: &str =
    r"scenarios\objects\covenant\military\cov_watchtower\cov_watchtower_pod\cov_watchtower_pod";
const GUARD: usize = RAMP_START + 3;

#[derive(Clone, Copy, Serialize)]
struct Piece {
    name: &'static str,
    object: u32,
    tag: u32,
    kind: u8,
    position: Point,
}

#[derive(Clone, Default, Serialize)]
pub(super) struct Station {
    #[serde(skip)]
    plan: Option<Outpost>,
    pieces: Vec<Piece>,
    gunner: Option<u32>,
    refusals: Vec<String>,
}

impl Station {
    pub fn new(plan: Option<Outpost>) -> Self {
        Self {
            plan,
            ..Self::default()
        }
    }
}

fn lookup(name: &str, group: [u8; 4]) -> Result<u32, String> {
    sim_bridge::tag_names::datum_of(name, group).ok_or_else(|| format!("unavailable {name}"))
}

impl Job {
    async fn equipment(
        &self,
        cx: &Cx,
        scratch: u32,
        name: &'static str,
        tag: u32,
        kind: ObjectType,
        at: Point,
        forward: Point,
    ) -> Result<u32, String> {
        cx.read(|m| self.authorize(m, true))?;
        let object = calls::spawn(cx, scratch, tag, at, Some((forward, [0., 0., 1.])))
            .await
            .map_err(|e| format!("outpost: {e:?}"))?
            .map_err(|e| e.message)?;
        self.roster().bastion.pieces.push(Piece {
            name,
            object,
            tag,
            kind: kind as u8,
            position: at,
        });
        Ok(object)
    }

    async fn footing(
        &self,
        cx: &Cx,
        scratch: u32,
        [x, y, z]: Point,
        height: f32,
        ignore: Option<u32>,
    ) -> Result<Point, String> {
        let floor = guest::ground(cx, scratch, [x, y], z + 0.65, z - 0.65)
            .await
            .map_err(|e| e.to_string())?
            .filter(|f| (*f - z).abs() < 0.22)
            .ok_or("unsupported footing")?;
        let p = [x, y, floor];
        cx.read(|m| {
            self.authorize(m, true)?;
            if body(m, None).is_none_or(|b| distance2(b.at, p) < 12. * 12.) {
                return Err("player near outpost".into());
            }
            clearance(m, p, false, height, ignore)
        })?;
        Ok(p)
    }

    async fn tower(&self, cx: &Cx, scratch: u32, at: Point) -> Result<(), String> {
        let base = lookup(BASE, *b"mach")?;
        let pod = lookup(POD, *b"mach")?;
        let p = self.footing(cx, scratch, at, 7., None).await?;
        let dir = [-0.8, -0.6 * p[1].signum(), 0.];
        self.equipment(
            cx,
            scratch,
            "watchtower_base",
            base,
            ObjectType::Machine,
            p,
            dir,
        )
        .await?;
        // Deployed base-to-pod transform in the supplied e9 placement.
        let top = [p[0], p[1], p[2] + 2.97212];
        self.equipment(
            cx,
            scratch,
            "watchtower_pod",
            pod,
            ObjectType::Machine,
            top,
            dir,
        )
        .await?;
        Ok(())
    }

    async fn stores(&self, cx: &Cx, scratch: u32, points: [Point; 2]) -> Result<(), String> {
        let tag = lookup(CRATE, *b"bloc")?;
        for at in points {
            let mut p = self.footing(cx, scratch, at, 2., None).await?;
            p[2] += 0.12;
            self.equipment(
                cx,
                scratch,
                "cargo",
                tag,
                ObjectType::Crate,
                p,
                [-1., 0., 0.],
            )
            .await?;
        }
        Ok(())
    }

    async fn battery(&self, cx: &Cx, scratch: u32) -> Result<(), String> {
        let turret = lookup(TURRET, *b"vehi")?;
        let unit = cx.read(|m| {
            self.authorize(m, true)?;
            self.sample(m)?;
            self.roster()
                .members
                .get(GUARD)
                .filter(|a| a.alive && a.class_row == 3 && a.rider_squad.is_none())
                .map(|a| a.unit)
                .ok_or_else(|| "gunner unavailable".to_string())
        })?;
        let mut point = self.intent.post(GUARD);
        point[1] += 1.46 * point[1].signum();
        // Keep the gun off the centreline. A deep pier or a flank screen
        // can occupy this bay in some formations.
        if agent::hot::instances::latest()
            .1
            .iter()
            .flat_map(|i| &i.hulls)
            .any(|h| {
                h.planes.iter().all(|&[a, b, c, d]| {
                    a * point[0] + b * point[1] + c * (point[2] + 0.12) + c.min(0.) * 1.65
                        <= d + 0.82 * a.hypot(b)
                })
            })
        {
            return Err("turret bay obstructed".into());
        }
        let mut p = self.footing(cx, scratch, point, 2., Some(unit)).await?;
        p[2] += 0.17;
        let object = self
            .equipment(
                cx,
                scratch,
                "plasma_turret",
                turret,
                ObjectType::Vehicle,
                p,
                [-1., 0., 0.],
            )
            .await?;
        let label = cx
            .read(|m| objects::first_seat_label(m, object))
            .ok_or("missing gunner seat")?;
        cx.call(
            GuestCall::new(points::UNIT_ENTER_VEHICLE.base)
                .ebx(object)
                .args([unit, label]),
        )
        .await
        .map_err(|e| format!("turret boarding: {e:?}"))?;
        let seated = cx.read(|m| {
            let (objects::BIPED, b) = objects::get(m, DatumHandle(unit)).ok()?? else {
                return None;
            };
            (b.parent(m).ok()? == Some(DatumHandle(object)) && Unit::at(b.addr).seat(m).ok()? == 0)
                .then_some(())
        });
        seated.ok_or("gunner refused seat")?;
        let mut r = self.roster();
        r.members[GUARD].driver_of = Some(object);
        r.bastion.gunner = Some(unit);
        Ok(())
    }

    pub(super) async fn deploy_outpost(&self, cx: &Cx, scratch: u32) {
        let Some(plan) = self.roster().bastion.plan else {
            return;
        };
        let note = |result: Result<(), String>| {
            if let Err(reason) = result {
                self.roster().bastion.refusals.push(reason)
            }
        };
        if let Some(p) = plan.supply {
            note(self.stores(cx, scratch, p).await)
        }
        if self.defenders >= 12 {
            if let Some(p) = plan.lookout {
                note(self.tower(cx, scratch, p).await)
            }
        } else if self.defenders >= 10 {
            note(self.battery(cx, scratch).await)
        }
    }

    pub(super) async fn erase_outpost(&self, cx: &Cx) -> Result<(), String> {
        let pieces = self.roster().bastion.pieces.clone();
        for p in pieces.into_iter().rev() {
            let owned = cx.read(|m| {
                self.authorize(m, false)?;
                if p.kind == ObjectType::Vehicle as u8 {
                    flyover::owned(m, p.object, p.tag).map_err(|e| e.message)
                } else {
                    pickups::loose_object(m, p.object, p.tag, p.kind)
                }
            })?;
            if owned {
                cx.call(GuestCall::new(calls::addr::OBJECT_DELETE).args([p.object]))
                    .await
                    .map_err(|e| format!("outpost cleanup: {e:?}"))?;
            }
        }
        Ok(())
    }
}
