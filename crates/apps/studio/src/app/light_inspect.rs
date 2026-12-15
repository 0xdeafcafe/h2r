//! The Environment tool's per-light inspector (docs/apps/studio/light-lens.md,
//! "Per-light inspector"): the game's live lights (`sim.lights`, its
//! `lights` and its `glow` rows) as one list, a light chosen from it or
//! picked in the view (`render.pick {lights: true}`), and what the lens
//! shows of it: colour, radius, cone, source, and a sphere to frame.
//!
//! The calls go out once a frame (`Play::light_tools_pump`); this holds what
//! they asked and what the game answered.
use serde_json::{Value, json};

/// A call the lens or `light.inspect` leaves for the game.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// `sim.lights`.
    List,
    /// `render.pick {x, y, unit: fraction, lights: true}` at a point of the
    /// view.
    Pick([f32; 2]),
}

/// Which light is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chosen {
    /// The row of the last list ([`lights_of`]).
    Index(usize),
    /// The row of the last pick's `lights`, by its rank (strongest first).
    Pick(usize),
}

/// One light as the inspector shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct LightInfo {
    /// Its row in [`lights_of`]'s list; `usize::MAX` for a picked light no
    /// listed one matches.
    pub index: usize,
    pub handle: Option<String>,
    /// `placed`, `object`, `effect` or `glow`.
    pub source: String,
    pub definition: Option<String>,
    pub position: [f32; 3],
    pub radius: Option<f64>,
    pub intensity: Option<f64>,
    /// Linear colour: `colour_a` (a guest light) or `colour` (a glow light).
    pub colour: Option<[f64; 3]>,
    /// A guest light's second colour, `colour_b`.
    pub colour_b: Option<[f64; 3]>,
    /// Where it points (`forward`), when the game says.
    pub forward: Option<[f64; 3]>,
    /// The cone's angle in degrees, when the game says (`cone`).
    pub cone: Option<f64>,
    /// Drawn by the main view's ranking (`ranked.drawn`); a glow light is
    /// drawn by definition.
    pub drawn: Option<bool>,
    /// A placed light's row of the scenario's `light_fixtures` (`placement`).
    pub placement: Option<i64>,
    /// A structure glow's shader (`shader`) and a glow's region (`region`).
    pub shader: Option<String>,
    pub region: Option<i64>,
}

fn vec3(v: &Value) -> Option<[f64; 3]> {
    let a = v.as_array()?;
    Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?])
}

fn f32x3(v: [f64; 3]) -> [f32; 3] {
    [v[0] as f32, v[1] as f32, v[2] as f32]
}

impl LightInfo {
    fn of(index: usize, row: &Value) -> Option<LightInfo> {
        let position = f32x3(vec3(&row["position"])?);
        let glow = row["source"] == "glow";
        Some(LightInfo {
            index,
            handle: row["handle"].as_str().or_else(|| row["object"].as_str()).map(str::to_owned),
            source: row["source"].as_str().unwrap_or("unknown").to_owned(),
            definition: row["definition"].as_str().map(str::to_owned),
            position,
            radius: row["radius"].as_f64(),
            intensity: row["intensity"].as_f64().or_else(|| row["strength"].as_f64()),
            colour: vec3(&row["colour_a"]).or_else(|| vec3(&row["colour"])),
            colour_b: vec3(&row["colour_b"]),
            forward: vec3(&row["forward"]),
            cone: row["cone"].as_f64(),
            drawn: if glow { Some(true) } else { row["ranked"]["drawn"].as_bool() },
            placement: row["placement"].as_i64(),
            shader: row["shader"].as_str().map(str::to_owned),
            region: row["region"].as_i64(),
        })
    }

    /// The light's one line in the list.
    pub fn line(&self) -> String {
        let p = self.position;
        let r = self.radius.map_or("?".to_owned(), |r| format!("{r:.2}"));
        let n = if self.index == usize::MAX { "picked".to_owned() } else { format!("#{}", self.index) };
        format!("{n} {} r {r} at {:.1}, {:.1}, {:.1}", self.source, p[0], p[1], p[2])
    }

    pub fn json(&self) -> Value {
        json!({
            "index": (self.index != usize::MAX).then_some(self.index),
            "handle": self.handle,
            "source": self.source,
            "definition": self.definition,
            "position": self.position,
            "radius": self.radius,
            "intensity": self.intensity,
            "colour": self.colour,
            "colour_b": self.colour_b,
            "forward": self.forward,
            "cone": self.cone,
            "drawn": self.drawn,
        })
    }

    /// The sphere the camera frames: the light, and a span its reach sets
    /// (half the radius, 0.5 to 6 world units), so a big lamp is framed
    /// from where its pool shows and a small one from close by.
    pub fn frame_sphere(&self) -> ([f32; 3], f32) {
        let r = self.radius.map_or(1.0, |r| (r * 0.5) as f32);
        (self.position, r.clamp(0.5, 6.0))
    }
}

/// A `sim.lights` answer as one list: its guest lights in slot order, then
/// its glow lights. A row with no position is left out.
pub fn lights_of(answer: &Value) -> Vec<LightInfo> {
    let rows = answer["lights"].as_array().into_iter().flatten().chain(answer["glow"].as_array().into_iter().flatten());
    let mut out = Vec::new();
    for row in rows {
        if let Some(l) = LightInfo::of(out.len(), row) {
            out.push(l);
        }
    }
    out
}

/// The list's light nearest a pick's light (`render.pick`'s `lights` row,
/// its `position`), within `reach` world units.
pub fn match_pick(pick: &Value, lights: &[LightInfo], reach: f32) -> Option<usize> {
    let p = f32x3(vec3(&pick["position"])?);
    let d2 = |l: &LightInfo| (0..3).map(|i| (l.position[i] - p[i]).powi(2)).sum::<f32>();
    lights
        .iter()
        .filter(|l| d2(l) <= reach * reach)
        .min_by(|a, b| d2(a).total_cmp(&d2(b)))
        .map(|l| l.index)
}

/// A pick's lights, strongest first (`contribution`).
pub fn pick_lights(answer: &Value) -> Vec<Value> {
    let mut v: Vec<Value> = answer["lights"].as_array().cloned().unwrap_or_default();
    v.sort_by(|a, b| {
        let c = |x: &Value| x["contribution"].as_f64().unwrap_or(0.0);
        c(b).total_cmp(&c(a))
    });
    v
}

/// How near a pick's light must be to a listed one to be the same light.
pub const PICK_REACH: f32 = 0.25;

/// What the inspector holds between frames.
#[derive(Debug, Default)]
pub struct Inspector {
    pub asks: Vec<Ask>,
    /// The last `sim.lights` answer as a list.
    pub lights: Option<Vec<LightInfo>>,
    /// The last pick's lights, strongest first, and the point it was at.
    pub picked: Option<([f32; 2], Vec<Value>)>,
    pub chosen: Option<Chosen>,
    /// Frame the chosen light once it is known (a pick's answer, a list).
    pub frame_when_known: bool,
    pub note: Option<String>,
    /// Set by a read of the lens or `light.inspect`: the pump reads the
    /// list again when the last read is old.
    pub wanted: bool,
    pub last_list: Option<std::time::Instant>,
    /// The points of the picks in flight, oldest first.
    pub pending: Vec<[f32; 2]>,
    pub listing: bool,
    /// The next Inspect click in the World picks a light
    /// (`Play::light_tools_pump` reads it).
    pub armed: bool,
}

impl Inspector {
    /// Asks for a pick at `at` (fractions of the view); its strongest light
    /// is chosen when the answer comes.
    pub fn pick(&mut self, at: [f32; 2], frame: bool) {
        self.asks.push(Ask::Pick(at));
        self.chosen = Some(Chosen::Pick(0));
        self.frame_when_known = frame;
    }

    /// Chooses the list's row `index`.
    pub fn choose(&mut self, index: usize, frame: bool) {
        self.chosen = Some(Chosen::Index(index));
        self.frame_when_known = frame;
        if self.lights.is_none() {
            self.asks.push(Ask::List);
        }
    }

    /// The light shown: the chosen row, or the listed light a picked one
    /// matches (else the picked light alone, from its own fields).
    pub fn shown(&self) -> Option<LightInfo> {
        let lights = self.lights.as_deref().unwrap_or_default();
        match self.chosen? {
            Chosen::Index(i) => lights.get(i).cloned(),
            Chosen::Pick(rank) => {
                let (_, picked) = self.picked.as_ref()?;
                let p = picked.get(rank)?;
                match match_pick(p, lights, PICK_REACH) {
                    Some(i) => lights.get(i).cloned(),
                    None => LightInfo::of(usize::MAX, &json!({
                        "position": p["position"],
                        "source": p["source"].as_str().unwrap_or("picked"),
                        "colour": p["rgb"],
                    })),
                }
            }
        }
    }

    /// A `sim.lights` answer.
    pub fn listed(&mut self, answer: &Value) {
        self.listing = false;
        self.lights = Some(lights_of(answer));
        self.note = None;
    }

    /// A `render.pick` answer for the oldest pick in flight.
    pub fn picked_answer(&mut self, answer: &Value) {
        let at = if self.pending.is_empty() { [0.5, 0.5] } else { self.pending.remove(0) };
        let lights = pick_lights(answer);
        self.note = lights.is_empty().then(|| "No dynamic light lit that point".to_owned());
        self.picked = Some((at, lights));
        // The list is read again, so the picked light matches a fresh row.
        self.asks.push(Ask::List);
    }

    /// Drops what waits on a game that is gone.
    pub fn forget(&mut self) {
        self.pending.clear();
        self.listing = false;
        self.asks.clear();
    }

    pub fn json(&self) -> Value {
        json!({
            "count": self.lights.as_ref().map(Vec::len),
            "lights": self.lights.as_ref().map(|l| l.iter().map(LightInfo::json).collect::<Vec<_>>()),
            "picked": self.picked.as_ref().map(|(at, lights)| json!({"at": at, "lights": lights})),
            "chosen": self.chosen.map(|c| match c {
                Chosen::Index(i) => json!({"index": i}),
                Chosen::Pick(r) => json!({"pick": r}),
            }),
            "light": self.shown().map(|l| l.json()),
            "pending": !self.pending.is_empty() || self.listing || !self.asks.is_empty(),
            "note": self.note,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `sim.lights` answer: a placed lamp, an unlit attachment's light and
    /// a glow light.
    fn answer() -> Value {
        json!({
            "tick": 120,
            "lights": [
                {"handle": "0xe97d0001", "source": "placed", "definition": "0xe1230004", "position": [3.0, 4.0, 1.5],
                 "radius": 8.0, "intensity": 1.0, "colour_a": [1.0, 0.8, 0.6], "colour_b": [0.2, 0.2, 0.2],
                 "forward": [0.0, 0.0, -1.0], "ranked": {"drawn": true}},
                {"handle": "0xe97e0002", "source": "object", "radius": 2.0},
                {"handle": "0xe97f0003", "source": "effect", "position": [10.0, 0.0, 0.0], "radius": 1.0, "ranked": null},
            ],
            "glow": [{"source": "glow", "object": "0xe1000009", "position": [0.0, 0.0, 2.0], "radius": 3.0,
                      "colour": [0.0, 0.5, 1.0], "strength": 2.0}],
        })
    }

    #[test]
    fn the_list_is_the_games_lights_then_its_glow() {
        let l = lights_of(&answer());
        let sources: Vec<&str> = l.iter().map(|l| l.source.as_str()).collect();
        assert_eq!(sources, ["placed", "effect", "glow"], "a light with no position is left out");
        assert_eq!(l.iter().map(|l| l.index).collect::<Vec<_>>(), [0, 1, 2]);
        let lamp = &l[0];
        assert_eq!((lamp.colour, lamp.colour_b, lamp.forward), (Some([1.0, 0.8, 0.6]), Some([0.2, 0.2, 0.2]), Some([0.0, 0.0, -1.0])));
        assert_eq!((lamp.radius, lamp.drawn, lamp.cone), (Some(8.0), Some(true), None));
        assert_eq!((l[2].colour, l[2].intensity, l[2].drawn), (Some([0.0, 0.5, 1.0]), Some(2.0), Some(true)));
        assert_eq!(l[1].drawn, None);
        assert_eq!(lamp.frame_sphere(), ([3.0, 4.0, 1.5], 4.0));
        assert_eq!(l[1].frame_sphere().1, 0.5, "a small light is framed from close by");
    }

    #[test]
    fn a_picked_light_is_the_nearest_listed_one() {
        let l = lights_of(&answer());
        assert_eq!(match_pick(&json!({"position": [3.1, 4.0, 1.5]}), &l, PICK_REACH), Some(0));
        assert_eq!(match_pick(&json!({"position": [5.0, 5.0, 5.0]}), &l, PICK_REACH), None);
        let mut i = Inspector::default();
        i.pick([0.4, 0.6], true);
        i.pending.push([0.4, 0.6]);
        i.listed(&answer());
        i.picked_answer(&json!({"lights": [
            {"n": 1, "position": [10.0, 0.0, 0.1], "contribution": 0.1, "rgb": [0.1, 0.1, 0.1]},
            {"n": 3, "position": [3.0, 4.0, 1.6], "contribution": 0.4, "rgb": [0.3, 0.2, 0.1]},
        ]}));
        assert_eq!(i.shown().unwrap().handle.as_deref(), Some("0xe97d0001"), "the strongest is chosen");
        assert!(i.frame_when_known);
        assert_eq!(i.asks, [Ask::Pick([0.4, 0.6]), Ask::List], "a pick reads the list again");
        // A picked light no listed one matches is shown from its own fields.
        i.picked = Some(([0.5, 0.5], vec![json!({"position": [50.0, 0.0, 0.0], "rgb": [1.0, 0.0, 0.0]})]));
        let alone = i.shown().unwrap();
        assert_eq!((alone.source.as_str(), alone.colour), ("picked", Some([1.0, 0.0, 0.0])));
        i.choose(2, false);
        assert_eq!(i.shown().unwrap().source, "glow");
        assert!(!i.frame_when_known);
    }
}
