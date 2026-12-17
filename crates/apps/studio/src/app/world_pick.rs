//! Pick anything drawn in the World (docs/apps/studio/world-pick.md): the
//! hover asks the paired game's `world.pick` at the pointer, one call at a
//! time with the newest point (`play::world_pick`), and a click opens the
//! record's source in the Inspector beside the World: a cluster or an
//! instance's definition and its shader, water's shader, a light's `ligh`,
//! a flare's lens, a decal's bitmap, an object's definition.
//!
//! A placement or a live object under the pointer is Studio's own pick and
//! comes first (`viewport/tools.rs`); this answers everything else.

use std::time::{Duration, Instant};

use agent_proto_render::{PickKind, PickRecord, WorldPick, short_tag_name};
use geometry_edit::Target;
use map::TagId;
use serde_json::{Value, json};

use super::{Action, App, NavAction, Selection};

/// A call that has not answered by now is given up, so the next point goes.
const STALE: Duration = Duration::from_millis(1500);
/// How far (a fraction of the picture) the pointer may be from an
/// answer's point for the answer to be the pointer's.
pub const NEAR: f32 = 0.006;

/// What the call in flight asked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    /// The pointer's point: the answer is the hover.
    Hover([f32; 2]),
    /// A click: the answer is selected.
    Click([f32; 2]),
}

impl Ask {
    pub fn at(self) -> [f32; 2] {
        match self {
            Ask::Hover(at) | Ask::Click(at) => at,
        }
    }
}

/// What Studio opens for a record.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Source {
    /// `Cluster 14 · bsp_02`, `Instance 3 · definition 12 (×12) · bsp_02`.
    pub label: String,
    /// The cluster or the instance's definition.
    pub area: Option<Target>,
    /// The tag the Inspector opens: the shader, `ligh`, lens, bitmap or
    /// object definition.
    pub tag: Option<TagId>,
    /// An instance's definition and how many placements of the BSP use it.
    pub definition: Option<(i16, usize)>,
}

/// A record a click picked, with its source.
#[derive(Clone, Debug, PartialEq)]
pub struct Picked {
    pub record: PickRecord,
    /// The rest under the point, as the answer listed them.
    pub under: Vec<PickRecord>,
    pub source: Source,
}

/// The hover, the click and the call between them and the game.
#[derive(Debug, Default)]
pub struct WorldPicks {
    /// The pointer over the World's picture (fractions), while a hover may
    /// ask: in the objects mode, no tool armed, nothing of Studio's under it.
    pub pointer: Option<[f32; 2]>,
    /// A click still to answer.
    pub click: Option<[f32; 2]>,
    in_flight: Option<(Ask, u64, Instant)>,
    stale_hover: bool,
    serial: u64,
    /// The newest hover answer, with the point it is for.
    pub hover: Option<([f32; 2], WorldPick)>,
    pub picked: Option<Picked>,
    /// Why the last call did not answer.
    pub note: Option<String>,
    /// Each BSP's instanced-geometry placements' definitions, for the
    /// world revision.
    instances: Option<(u64, Vec<Vec<i16>>)>,
    /// The hovered record's source, by its key and the world revision.
    hover_source: Option<(String, u64, Source)>,
}

fn near(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).abs() <= NEAR && (a[1] - b[1]).abs() <= NEAR
}

impl WorldPicks {
    /// The pointer moved (or left: `None`, which drops the hover).
    pub fn point(&mut self, at: Option<[f32; 2]>) {
        self.pointer = at;
        if at.is_none() {
            self.hover = None;
        }
    }

    /// The same screen point sees different geometry after a camera move.
    /// Keep a pending click and wait out any hover already on the wire.
    pub(crate) fn camera_moved(&mut self) {
        self.hover = None;
        self.stale_hover = true;
    }

    /// The one call to send now, if any: a click first, else the pointer's
    /// point when the hover is not already for it. None while one is in
    /// flight, until it is stale.
    pub fn next_call(&mut self, now: Instant) -> Option<(u64, Value)> {
        self.next_call_in(now, crate::play::pane_size::WHOLE)
    }

    pub(crate) fn next_call_in(&mut self, now: Instant, rect: [f32; 4]) -> Option<(u64, Value)> {
        if self.in_flight.is_some_and(|(_, _, at)| now.duration_since(at) < STALE) {
            return None;
        }
        let ask = match (self.click.take(), self.pointer) {
            (Some(at), _) => Ask::Click(at),
            (None, Some(at)) if !self.hover.as_ref().is_some_and(|(h, _)| near(*h, at)) => Ask::Hover(at),
            _ => return None,
        };
        self.serial = self.serial.wrapping_add(1);
        self.in_flight = Some((ask, self.serial, now));
        self.stale_hover = false;
        let [x, y] = crate::play::pane_size::in_frame(rect, ask.at());
        Some((self.serial, json!({"x": x, "y": y, "unit": "fraction"})))
    }

    /// Whether a call is in flight.
    pub fn pending(&self) -> bool {
        self.in_flight.is_some()
    }

    /// The game's answer to call `serial`. A hover's answer becomes the
    /// hover; a click's is handed back to be selected. An answer to a call
    /// given up is dropped.
    pub fn answered(&mut self, serial: u64, result: Result<Value, String>) -> Option<WorldPick> {
        let (ask, _, _) = self.in_flight.filter(|(_, s, _)| *s == serial)?;
        self.in_flight = None;
        if self.stale_hover && matches!(ask, Ask::Hover(_)) {
            return None;
        }
        let answer = result.and_then(|v| serde_json::from_value::<WorldPick>(v).map_err(|e| format!("world.pick: {e}")));
        match answer {
            Ok(answer) => {
                self.note = None;
                match ask {
                    Ask::Hover(at) => {
                        self.hover = self.pointer.is_some().then_some((at, answer));
                        None
                    }
                    Ask::Click(_) => Some(answer),
                }
            }
            Err(why) => {
                self.note = Some(why);
                if matches!(ask, Ask::Hover(_)) {
                    self.hover = None;
                }
                None
            }
        }
    }

    /// The hover's answer when it is for the point `at`.
    pub fn hover_at(&self, at: [f32; 2]) -> Option<&WorldPick> {
        self.hover.as_ref().filter(|(h, _)| near(*h, at)).map(|(_, a)| a)
    }

    /// The thing seen under `at`, from the hover, unless it is the sky
    /// (the viewport's own sky pick answers that).
    pub fn seen_at(&self, at: [f32; 2]) -> Option<&PickRecord> {
        self.hover_at(at)?.hit.as_ref().filter(|r| r.pick_kind() != Some(PickKind::Sky))
    }

    /// Lose the hover, the asks and the pick (the game went).
    pub fn forget(&mut self) {
        self.pointer = None;
        self.click = None;
        self.in_flight = None;
        self.hover = None;
    }

    /// The state, as `world.pick` answers it.
    pub fn json(&self) -> Value {
        let record = |r: &PickRecord| serde_json::to_value(r).unwrap_or(Value::Null);
        json!({
            "pointer": self.pointer,
            "pending": self.pending(),
            "hover": self.hover.as_ref().map(|(at, a)| json!({
                "at": at,
                "hit": a.hit.as_ref().map(record),
                "under": a.under.iter().map(record).collect::<Vec<_>>(),
            })),
            "picked": self.picked.as_ref().map(|p| json!({
                "record": record(&p.record),
                "label": p.source.label,
                "area": p.source.area.map(|t| t.id()),
                "tag": p.source.tag.map(|t| format!("{:#010x}", t.0)),
                "definition": p.source.definition.map(|(d, n)| json!({"index": d, "placements": n})),
                "under": p.under.iter().map(record).collect::<Vec<_>>(),
            })),
            "note": self.note,
        })
    }
}

/// The group a record's tag is of: a structure part's shader, a light's
/// `ligh`, a flare's lens, a decal's bitmap; an object's definition is
/// any object group.
fn group_of(kind: PickKind) -> Option<[u8; 4]> {
    match kind {
        PickKind::Cluster | PickKind::Instance | PickKind::Water => Some(*b"shad"),
        PickKind::Light => Some(*b"ligh"),
        PickKind::Flare => Some(*b"lens"),
        PickKind::Decal => Some(*b"bitm"),
        PickKind::Object | PickKind::Sky => None,
    }
}

impl App {
    /// The open map's tag named `name`, of `group` when given.
    fn tag_named(&mut self, name: &str, group: Option<[u8; 4]>) -> Option<TagId> {
        self.sync_tags();
        self.tags
            .tags()
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(name) && group.is_none_or(|g| t.group.0 == g))
            .map(|t| t.id)
    }

    /// Placement `placement` of BSP `bsp`'s instanced geometry: its
    /// definition and how many of the BSP's placements use it.
    pub fn instance_definition(&mut self, bsp: u16, placement: u16) -> Option<(i16, usize)> {
        let rev = self.session.world_rev();
        if !self.pairing.world_pick.instances.as_ref().is_some_and(|(r, _)| *r == rev) {
            let groups = self.bsp_groups();
            let defs: Vec<Vec<i16>> = self
                .session
                .source()
                .cloned()
                .and_then(|source| source.open().ok())
                .map(|mut map| {
                    groups
                        .iter()
                        .map(|g| {
                            ::tags::structure::StructureRender::read(&mut map, g.tag)
                                .map(|r| r.instances.iter().map(|i| i.definition).collect::<Vec<i16>>())
                                .unwrap_or_default()
                        })
                        .collect()
                })
                .unwrap_or_default();
            self.pairing.world_pick.instances = Some((rev, defs));
        }
        let defs = self.pairing.world_pick.instances.as_ref()?.1.get(usize::from(bsp))?;
        let d = *defs.get(usize::from(placement))?;
        Some((d, defs.iter().filter(|x| **x == d).count()))
    }

    /// What a record stands for in the open level: its area, its tag and
    /// a label that names them.
    pub fn world_pick_source(&mut self, r: &PickRecord) -> Source {
        let mut s = Source { label: r.label.clone(), ..Source::default() };
        let Some(kind) = r.pick_kind() else {
            return s;
        };
        let named = match kind {
            PickKind::Cluster | PickKind::Instance | PickKind::Water => r.shader.clone(),
            _ => r.definition.clone(),
        };
        s.tag = named.as_deref().and_then(|n| self.tag_named(n, group_of(kind)));
        if !matches!(kind, PickKind::Cluster | PickKind::Instance | PickKind::Water) {
            return s;
        }
        let bsp = r.bsp.unwrap_or(0);
        let groups = self.bsp_groups();
        let Some(group) = groups.get(usize::from(bsp)) else {
            return s;
        };
        let bsp_name = short_tag_name(&group.name).to_owned();
        let shader = r.shader.as_deref().map(short_tag_name);
        match (r.cluster, r.instance) {
            (Some(c), _) => {
                s.area = group.clusters.iter().find(|row| row.target.index == u32::from(c)).map(|row| row.target);
                s.label = format!("Cluster {c} · {bsp_name}");
            }
            (None, Some(p)) => {
                s.definition = self.instance_definition(bsp, p);
                let def = s.definition.map(|(d, _)| d);
                s.area = def.and_then(|d| group.instances.iter().find(|row| i64::from(row.target.index) == i64::from(d)).map(|row| row.target));
                s.label = match s.definition {
                    Some((d, n)) => format!("Instance {p} · definition {d} (×{n}) · {bsp_name}"),
                    None => format!("Instance {p} · {bsp_name}"),
                };
            }
            (None, None) => {}
        }
        if kind == PickKind::Water {
            s.label = format!("Water · {} shader", shader.unwrap_or("water"));
        }
        s
    }

    /// [`Self::world_pick_source`] kept for the hovered record, which the
    /// viewport labels every frame.
    pub fn hover_source(&mut self, r: &PickRecord) -> Source {
        let rev = self.session.world_rev();
        if let Some((key, at, s)) = &self.pairing.world_pick.hover_source
            && *key == r.key
            && *at == rev
        {
            return s.clone();
        }
        let s = self.world_pick_source(r);
        self.pairing.world_pick.hover_source = Some((r.key.clone(), rev, s.clone()));
        s
    }

    /// Select what a record stands for: its area and its tag, the tag
    /// opened in the Inspector beside the World (no page or tool changes).
    pub fn select_world_pick(&mut self, record: PickRecord, under: Vec<PickRecord>) {
        if record.pick_kind() == Some(PickKind::Sky) {
            self.pairing.world_pick.picked = None;
            self.pairing.environment.picked =
                Some(crate::app::sky_pick::open_sky_pick(record.point, crate::app::sky_pick::has_clouds(self)));
            return;
        }
        let source = self.world_pick_source(&record);
        self.pairing.environment.picked = None;
        self.areas.hover = None;
        self.areas.selected = source.area;
        match source.tag {
            Some(tag) => {
                if let Err(e) = self.navigate(NavAction::SelectTag(tag)) {
                    self.error(e);
                }
            }
            None => self.run(Action::Select(None)),
        }
        self.pairing.world_pick.picked = Some(Picked { record, under, source });
    }

    /// A click's answer: its seen thing is selected; nothing (or the sky
    /// with no sky to show) clears the pick.
    pub fn land_world_click(&mut self, answer: WorldPick) {
        match answer.hit {
            Some(mut hit) => {
                if hit.pick_kind() == Some(PickKind::Sky) {
                    hit.point = answer.direction;
                }
                self.select_world_pick(hit, answer.under);
            }
            None => self.pairing.world_pick.picked = None,
        }
    }

    /// The pick while it is still what the Inspector shows: its tag
    /// selected, or with no tag nothing else selected and its area kept.
    pub fn world_picked(&self) -> Option<&Picked> {
        let p = self.pairing.world_pick.picked.as_ref()?;
        let still = match p.source.tag {
            Some(tag) => self.selection() == Some(Selection::Tag(tag)),
            None => self.selection().is_none() && self.areas.selected == p.source.area,
        };
        still.then_some(p)
    }

    /// Let go of the pick (a click elsewhere selected something else).
    pub fn drop_world_pick(&mut self) {
        if let Some(p) = self.pairing.world_pick.picked.take()
            && p.source.area.is_some()
            && self.areas.selected == p.source.area
            && self.areas.mode == crate::app::bsp_areas::AreaMode::Objects
        {
            self.areas.selected = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(kind: &str) -> Value {
        json!({
            "frame": 3, "view": "game:0:0", "window": [1280, 720],
            "origin": [0.0, 0.0, 0.0], "direction": [1.0, 0.0, 0.0],
            "hit": {"id": [0x0100_0000, 0], "key": "cluster:01000000:00000000", "kind": kind,
                    "label": "Cluster 0 · bsp 0", "distance": 2.0, "point": [2.0, 0.0, 0.0],
                    "bsp": 0, "cluster": 0, "part": 0, "tested": "triangles"},
        })
    }

    #[test]
    fn world_camera_overscan_keeps_hover_in_pane_coordinates() {
        let mut w = WorldPicks::default();
        let now = Instant::now();
        let rect = crate::play::pane_size::crop([960., 600.], [1248, 780], 1.30);
        w.point(Some([0., 1.]));
        let (serial, params) = w.next_call_in(now, rect).unwrap();
        assert!((params["x"].as_f64().unwrap() - 144. / 1248.).abs() < 1e-6);
        assert!((params["y"].as_f64().unwrap() - 690. / 780.).abs() < 1e-6);
        assert_eq!(params["unit"], "fraction");
        w.answered(serial, Ok(answer("cluster")));
        assert!(w.hover_at([0., 1.]).is_some());
        assert!(w.next_call_in(now, rect).is_none());
    }

    #[test]
    fn world_camera_discards_late_hover_rays() {
        let mut w = WorldPicks::default();
        let now = Instant::now();
        w.point(Some([0., 1.]));
        let (serial, params) = w.next_call(now).unwrap();
        assert_eq!(params, json!({"x": 0.0, "y": 1.0, "unit": "fraction"}));
        w.camera_moved();
        assert!(w.next_call(now).is_none());
        w.answered(serial, Ok(answer("cluster")));
        assert!(w.hover.is_none());
        let (serial, _) = w.next_call(now).unwrap();
        w.answered(serial, Ok(answer("cluster")));
        assert!(w.hover_at([0., 1.]).is_some());
        w.camera_moved();
        assert!(w.hover.is_none());
    }

    #[test]
    fn one_call_at_a_time_with_the_newest_point() {
        let mut w = WorldPicks::default();
        let t0 = Instant::now();
        assert_eq!(w.next_call(t0), None, "no pointer, no click");
        w.point(Some([0.5, 0.5]));
        let (first, params) = w.next_call(t0).unwrap();
        assert_eq!(params, json!({"x": 0.5, "y": 0.5, "unit": "fraction"}));
        // The pointer moves twice while the call is out: nothing more goes.
        w.point(Some([0.6, 0.5]));
        w.point(Some([0.7, 0.5]));
        assert_eq!(w.next_call(t0), None);
        assert_eq!(w.answered(first, Ok(answer("cluster"))), None, "a hover's answer is not a click's");
        assert!(w.hover_at([0.5, 0.5]).is_some() && w.hover_at([0.7, 0.5]).is_none());
        // The newest point goes next, and the answer to an old call is dropped.
        let (second, params) = w.next_call(t0).unwrap();
        assert_eq!(params["x"], json!(0.7f32));
        assert_eq!(w.answered(first, Ok(answer("cluster"))), None);
        assert!(w.pending());
        // A hover already for the pointer's point asks nothing more.
        w.answered(second, Ok(answer("cluster")));
        assert_eq!(w.next_call(t0), None);
        assert_eq!(w.seen_at([0.7, 0.5]).map(|r| r.kind.as_str()), Some("cluster"));
        // A call never answered is given up.
        w.point(Some([0.1, 0.1]));
        let (_lost, _) = w.next_call(t0).unwrap();
        assert_eq!(w.next_call(t0 + Duration::from_millis(100)), None);
        assert!(w.next_call(t0 + STALE).is_some());
    }

    #[test]
    fn a_click_goes_before_the_hover_and_its_answer_is_handed_back() {
        let mut w = WorldPicks::default();
        let t0 = Instant::now();
        w.point(Some([0.2, 0.2]));
        w.click = Some([0.3, 0.3]);
        let (serial, params) = w.next_call(t0).unwrap();
        assert_eq!(params["x"], json!(0.3f32));
        let got = w.answered(serial, Ok(answer("cluster"))).unwrap();
        assert_eq!(got.hit.unwrap().cluster, Some(0));
        // An error says why and drops nothing else.
        let (serial, _) = w.next_call(t0).unwrap();
        assert_eq!(w.answered(serial, Err("no scene has sealed yet".into())), None);
        assert_eq!(w.note.as_deref(), Some("no scene has sealed yet"));
        // The pointer leaving drops the hover; the sky is not a seen thing.
        let (serial, _) = w.next_call(t0).unwrap();
        w.answered(serial, Ok(answer("sky")));
        assert!(w.hover_at([0.2, 0.2]).is_some() && w.seen_at([0.2, 0.2]).is_none());
        w.point(None);
        assert!(w.hover.is_none());
    }
}
