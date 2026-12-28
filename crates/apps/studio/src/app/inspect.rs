//! Inspect's addresses and the Face lens's Draft (docs/apps/studio/inspect.md,
//! "Pick anything" and "A face").
//!
//! A click on the World's picture is `render.pick` on the game; its answer is
//! turned here into the address the chain hops to: `game:face/<bsp>/<c or i
//! n>/<part>/<triangle>` for a structure hit, `game:object/<handle>` for an
//! object, `game:pixel/<view>/<x>,<y>@<frame>` for a Shift-click. A face is
//! explained by Studio from the open level's `sbsp` (the same vertex and
//! index streams the Draft draws), with no game, and the same analysis runs
//! over a whole level as `check.run geometry.seams`.
//!
//! `c7` is cluster 7 and `i3` is placement 3 of the instanced geometry; a
//! placement's face is explained in its definition's own space.
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use geometry_edit::mesh_edit::Source;
use geometry_edit::mesh_edit::seams::{self, Finding, Kind, Soup, Tolerances};
use geometry_edit::{GeometrySession, Target};
use scenario_edit::geometry::RawFiles;
use serde_json::{Value, json};

use super::App;
use super::graph::Address;
use super::places;

/// Which side of a BSP a face is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Area {
    Cluster(u16),
    /// A placement of instanced geometry.
    Instance(u16),
}

impl Area {
    fn word(self) -> String {
        match self {
            Area::Cluster(n) => format!("c{n}"),
            Area::Instance(n) => format!("i{n}"),
        }
    }

    fn parse(s: &str) -> Option<Area> {
        let n = s.get(1..)?.parse().ok()?;
        match s.as_bytes().first()? {
            b'c' => Some(Area::Cluster(n)),
            b'i' => Some(Area::Instance(n)),
            _ => None,
        }
    }
}

/// A face as the game's pick names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FaceAddr {
    pub bsp: u16,
    pub area: Area,
    pub part: u32,
    pub triangle: u32,
}

impl FaceAddr {
    /// The text after `game:`.
    pub fn rest(&self) -> String {
        format!("face/{}/{}/{}/{}", self.bsp, self.area.word(), self.part, self.triangle)
    }

    pub fn address(&self) -> Address {
        game(self.rest())
    }

    /// `face/<bsp>/<c or i n>/<part>/<triangle>`.
    pub fn parse(rest: &str) -> Result<FaceAddr, String> {
        let bad = || format!("game:{rest}: wants face/<bsp>/<c<cluster> or i<placement>>/<part>/<triangle>");
        let mut it = rest.strip_prefix("face/").ok_or_else(bad)?.split('/');
        let (bsp, area, part, triangle) = (it.next(), it.next(), it.next(), it.next());
        if it.next().is_some() {
            return Err(bad());
        }
        Ok(FaceAddr {
            bsp: bsp.and_then(|s| s.parse().ok()).ok_or_else(bad)?,
            area: area.and_then(Area::parse).ok_or_else(bad)?,
            part: part.and_then(|s| s.parse().ok()).ok_or_else(bad)?,
            triangle: triangle.and_then(|s| s.parse().ok()).ok_or_else(bad)?,
        })
    }
}

fn game(rest: String) -> Address {
    Address::Other { kind: "game".into(), rest }
}

/// `game:pixel/<view>/<x>,<y>@<frame>`.
pub fn pixel_address(view: &str, x: u32, y: u32, frame: u64) -> Address {
    game(format!("pixel/{view}/{x},{y}@{frame}"))
}

/// What a `game:` address is, for the lenses it has.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    Face(FaceAddr),
    Pixel,
    /// `game:`, `game:object/..` and the rest the Engine bench knows.
    Other,
}

pub fn place_of(rest: &str) -> Place {
    if rest.starts_with("face/") {
        FaceAddr::parse(rest).map_or(Place::Other, Place::Face)
    } else if rest.starts_with("pixel/") {
        Place::Pixel
    } else {
        Place::Other
    }
}

/// What a click's `render.pick` answer leads to.
#[derive(Clone, Debug, PartialEq)]
pub struct Landing {
    /// The nearest hit's address, or the pixel's.
    pub hop: Address,
    /// The other hits, nearest first: the rail's rows.
    pub rail: Vec<Address>,
    /// Each hit's own `render.pick` row by its address (the pixel's by the
    /// face under it), for `bary` and `vertices`.
    pub hits: BTreeMap<String, Value>,
}

pub fn hit_address(hit: &Value) -> Option<Address> {
    match hit["kind"].as_str()? {
        "structure" => {
            let area = match (hit["cluster"].as_u64(), hit["instance"].as_u64()) {
                (Some(c), _) => Area::Cluster(u16::try_from(c).ok()?),
                (None, Some(i)) => Area::Instance(u16::try_from(i).ok()?),
                _ => return None,
            };
            Some(
                FaceAddr {
                    bsp: u16::try_from(hit["bsp"].as_u64()?).ok()?,
                    area,
                    part: u32::try_from(hit["part"].as_u64()?).ok()?,
                    triangle: u32::try_from(hit["triangle"].as_u64()?).ok()?,
                }
                .address(),
            )
        }
        "object" => {
            let text = hit["handle"].as_str()?;
            let id = u32::from_str_radix(text.trim_start_matches("0x"), 16).ok()?;
            Some(places::game_address(id))
        }
        _ => None,
    }
}

/// The hop of a click at `point` (fractions of the picture) from the game's
/// `render.pick` answer. A Shift-click, or a click that meets nothing, hops
/// to the pixel.
pub fn landing(answer: &Value, point: [f32; 2], shift: bool) -> Landing {
    let rows: Vec<&Value> = answer["hits"].as_array().into_iter().flatten().collect();
    let addressed: Vec<(Address, &Value)> = rows.iter().filter_map(|h| Some((hit_address(h)?, *h))).collect();
    let [w, h] = [answer["window"][0].as_f64().unwrap_or(0.0), answer["window"][1].as_f64().unwrap_or(0.0)];
    let pixel = pixel_address(
        answer["view"].as_str().unwrap_or("game"),
        (f64::from(point[0]) * w).round() as u32,
        (f64::from(point[1]) * h).round() as u32,
        answer["frame"].as_u64().unwrap_or(0),
    );
    let mut hits: BTreeMap<String, Value> = addressed.iter().map(|(a, h)| (a.to_string(), (*h).clone())).collect();
    let face_under = addressed.iter().find(|(a, _)| matches!(a, Address::Other { rest, .. } if rest.starts_with("face/")));
    if let Some((_, h)) = face_under {
        hits.insert(pixel.to_string(), (*h).clone());
    }
    match (shift, addressed.split_first()) {
        (false, Some(((nearest, _), rest))) => Landing {
            hop: nearest.clone(),
            rail: rest.iter().map(|(a, _)| a.clone()).collect(),
            hits,
        },
        _ => Landing { hop: pixel, rail: addressed.iter().map(|(a, _)| a.clone()).collect(), hits },
    }
}

/// A BSP's clusters as one soup, or one instanced definition: the streams a
/// face is looked up in.
#[derive(Debug)]
pub struct LevelSoup {
    pub source: Source,
    pub spans: Vec<Span>,
}

#[derive(Clone, Debug)]
pub struct Span {
    pub area: Area,
    pub triangles: Range<u32>,
    pub first_vertex: u32,
}

impl LevelSoup {
    pub fn soup(&self) -> Soup<'_> {
        Soup::of(&self.source)
    }

    fn span(&self, area: Area) -> Option<&Span> {
        self.spans.iter().find(|s| s.area == area)
    }

    /// The soup's triangle a face address names: by its `vertices` when the
    /// pick gave them (whatever the index order), else by its place in the
    /// part.
    pub fn find(&self, f: &FaceAddr, vertices: Option<[u32; 3]>) -> Option<u32> {
        let span = self.span(f.area)?;
        let soup = self.soup();
        if let Some(v) = vertices {
            let at = v.map(|i| i + span.first_vertex);
            if let Some(t) = soup.find_by_vertices(at).filter(|t| span.triangles.contains(t)) {
                return Some(t);
            }
        }
        span.triangles
            .clone()
            .filter(|&t| u32::from(soup.part(t)) == f.part)
            .nth(f.triangle as usize)
    }

    /// The address of a soup triangle.
    pub fn address_of(&self, bsp: u16, t: u32) -> Option<FaceAddr> {
        let span = self.spans.iter().find(|s| s.triangles.contains(&t))?;
        let soup = self.soup();
        let part = soup.part(t);
        let nth = (span.triangles.start..t).filter(|&u| soup.part(u) == part).count();
        Some(FaceAddr { bsp, area: span.area, part: u32::from(part), triangle: nth as u32 })
    }

    /// Where a finding is in the level, as a face address.
    pub fn area_of(&self, t: u32) -> Option<Area> {
        self.spans.iter().find(|s| s.triangles.contains(&t)).map(|s| s.area)
    }
}

/// What the Face lens shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Explained {
    pub address: String,
    pub face: seams::Face,
    pub material: Option<u16>,
    pub lightmap_rect: [[f32; 2]; 2],
    /// One row an edge: its address when it has a neighbour.
    pub neighbours: Vec<(seams::Neighbour, Option<String>)>,
    pub findings: Vec<Finding>,
    pub bary: Option<[f32; 3]>,
}

fn v3(v: [f32; 3]) -> Value {
    json!(v)
}

pub fn severity(kind: Kind) -> &'static str {
    match kind {
        Kind::NormalSplit | Kind::LightmapSeam | Kind::LightmapBleed => "note",
        _ => "warning",
    }
}

pub fn finding_json(f: &Finding, address: Option<String>) -> Value {
    json!({
        "kind": f.kind.name(),
        "severity": severity(f.kind),
        "at": v3(f.at),
        "size": f.size,
        "edge": f.edge.map(|e| json!([e[0], e[1]])),
        "why": f.why,
        "address": address,
    })
}

impl Explained {
    pub fn json(&self) -> Value {
        let f = &self.face;
        json!({
            "address": self.address,
            "source": "draft",
            "triangle": {
                "positions": f.positions, "normals": f.normals, "uvs": f.uvs,
                "lightmap_uvs": f.lightmap_uvs, "area": f.area,
                "texels_per_unit": Value::Null,
                "lightmap_uv_per_unit": f.lightmap_uv_per_unit,
            },
            "face_normal": v3(f.face_normal),
            "material": self.material,
            "shader": Value::Null,
            "lightmap": {"page": Value::Null, "rect": self.lightmap_rect},
            "bary": self.bary,
            "neighbours": self.neighbours.iter().map(|(n, a)| json!({
                "edge": n.edge, "triangle": a, "shared": n.shared.name(),
                "normal_angle": n.normal_angle.to_degrees(),
                "uv_gap": n.uv_gap, "lightmap_gap": n.lightmap_gap,
            })).collect::<Vec<_>>(),
            "findings": self.findings.iter().map(|f| finding_json(f, None)).collect::<Vec<_>>(),
            "missing": ["shader", "lightmap.page", "texels_per_unit"],
        })
    }
}

/// The face `f` of `level`, explained.
pub fn explain(level: &LevelSoup, f: &FaceAddr, hit: Option<&Value>) -> Result<Explained, String> {
    let vertices = hit.and_then(|h| {
        let v = h["vertices"].as_array()?;
        Some([v.first()?.as_u64()? as u32, v.get(1)?.as_u64()? as u32, v.get(2)?.as_u64()? as u32])
    });
    let bary = hit.and_then(|h| {
        let b = h["bary"].as_array()?;
        Some([b.first()?.as_f64()? as f32, b.get(1)?.as_f64()? as f32, b.get(2)?.as_f64()? as f32])
    });
    let t = level
        .find(f, vertices)
        .ok_or_else(|| format!("{}: the level has no such triangle (check that the same level is open in the game)", f.rest()))?;
    let soup = level.soup();
    let tol = Tolerances::default();
    let face = seams::face(&soup, t);
    let lm = face.lightmap_uvs;
    let rect = [
        [lm.iter().map(|p| p[0]).fold(f32::MAX, f32::min), lm.iter().map(|p| p[1]).fold(f32::MAX, f32::min)],
        [lm.iter().map(|p| p[0]).fold(f32::MIN, f32::max), lm.iter().map(|p| p[1]).fold(f32::MIN, f32::max)],
    ];
    let neighbours = seams::neighbours(&soup, t, &tol)
        .into_iter()
        .map(|n| {
            let at = n.triangle.and_then(|u| level.address_of(f.bsp, u)).map(|a| a.address().to_string());
            (n, at)
        })
        .collect();
    // A finding on an edge is on both of its faces.
    let corners = face.positions;
    let on_face = |p: [f32; 3]| corners.iter().any(|c| (0..3).all(|k| (c[k] - p[k]).abs() <= tol.weld * 2.0));
    let findings = seams::analyse(&soup, &tol)
        .into_iter()
        .filter(|x| x.triangle == t || x.edge.is_some_and(|e| on_face(e[0]) && on_face(e[1])))
        .collect();
    Ok(Explained {
        address: f.address().to_string(),
        face,
        material: level.source.materials.get(t as usize).copied(),
        lightmap_rect: rect,
        neighbours,
        findings,
        bary,
    })
}

/// What Inspect holds of the open level: the soups read for it and the
/// explanations drawn from them, forgotten when the level changes.
#[derive(Debug, Default)]
pub struct Cache {
    rev: Option<u64>,
    /// The level the last pick was on.
    map: Option<String>,
    soups: BTreeMap<(u16, Option<u16>), Arc<LevelSoup>>,
    pub faces: BTreeMap<String, Result<Explained, String>>,
}

fn read_target<R: std::io::Read + std::io::Seek>(
    session: &mut GeometrySession,
    map: &mut map::Map<R>,
    raw: &mut dyn ::tags::geometry::RawSource,
    t: Target,
) -> Result<Source, String> {
    session.open(map, raw, t).map_err(|e| format!("{}: {e}", t.id()))?;
    let mesh = session.mesh(t).ok_or_else(|| format!("{}: no mesh", t.id()))?;
    mesh.source().cloned().ok_or_else(|| format!("{}: no source", t.id()))
}

/// Add `s` to the soup as `area`'s span.
fn append(level: &mut LevelSoup, area: Area, s: Source) {
    let (v0, t0) = (level.source.positions.len() as u32, level.source.triangles.len() as u32);
    level.source.positions.extend(s.positions);
    level.source.corners.extend(s.corners);
    level.source.triangles.extend(s.triangles.iter().map(|t| t.map(|i| i + v0)));
    level.source.groups.extend(s.groups);
    level.source.materials.extend(s.materials);
    level.spans.push(Span { area, triangles: t0..level.source.triangles.len() as u32, first_vertex: v0 });
}

impl App {
    pub(crate) fn inspect_findings(&self, face: &str) -> Option<usize> {
        if self.inspect_cache.rev != Some(self.session.world_rev()) {
            return None;
        }
        let explanation = self.inspect_cache.faces.get(&format!("game:{face}"))?.as_ref().ok()?;
        Some(explanation.findings.len())
    }

    /// Compare the two faces on this edge of the Open level's triangle.
    pub(crate) fn choose_inspect_edge(&mut self, face: &Explained, edge: usize) -> Result<(), String> {
        if !face.neighbours.iter().any(|(neighbour, _)| neighbour.edge as usize == edge) {
            return Err("The face has three edges, numbered 0 to 2".into());
        }
        self.pairing.inspect.focus_face = Some(face.address.clone());
        self.pairing.inspect.edge = edge;
        Ok(())
    }

    /// Brings the World's camera round to the front of a face, near enough to
    /// see it by, where nothing of the level is in the way.
    pub(crate) fn frame_inspected(&mut self, face: &Explained) {
        use scenario_edit::geometry::{Ray, add, dot, scale, sub};
        /// Of the picture the face takes: what it lies in is seen round it.
        const ROOM: f32 = 1.6;
        /// How far off the face its own surface is left behind.
        const OFF: f32 = 0.05;
        let (at, normal) = (face.face.positions, face.face.face_normal);
        let middle: [f32; 3] = std::array::from_fn(|k| (at[0][k] + at[1][k] + at[2][k]) / 3.0);
        let far = |a: [f32; 3], b: [f32; 3]| {
            let d = sub(a, b);
            dot(d, d).sqrt()
        };
        let radius = at.iter().map(|p| far(*p, middle)).fold(0.0, f32::max) * ROOM;
        let from = add(middle, scale(normal, OFF));
        let cam = crate::camera::facing(self.session.camera(), normal);
        let to = crate::camera::frame_sphere_clear(&cam, middle, radius, |dir| {
            // Behind the face there is no room at all.
            if dot(dir, normal) <= 0.0 {
                return Some(0.0);
            }
            Some(far(self.session.surface_hit(&Ray { origin: from, dir })?, from))
        });
        *self.session.camera_mut() = to;
    }

    fn inspect_sync(&mut self) {
        let rev = Some(self.session.world_rev());
        if self.inspect_cache.rev == rev {
            return;
        }
        let map = self.session.map_name().map(str::to_owned);
        // The same address in another level is another face.
        if self.inspect_cache.map.is_some() && self.inspect_cache.map != map {
            let state = &mut self.pairing.inspect;
            (state.landed, state.sample, state.point, state.focus_face) = (None, None, None, None);
            state.rail.clear();
            state.hits.clear();
        }
        self.inspect_cache = Cache { rev, map, ..Cache::default() };
    }

    /// A pick's answer: the chain hops to its nearest hit, the rest are the
    /// rail's rows.
    pub fn land_pick(&mut self, answer: &Value, at: [f32; 2], shift: bool) {
        self.inspect_sync();
        let landed = landing(answer, at, shift);
        let state = &mut self.pairing.inspect;
        state.rail = landed.rail;
        // A second click on the same triangle can have different barycentrics.
        // Expire the pick-dependent cache, including old pixel addresses.
        for key in state.hits.keys().chain(landed.hits.keys()) {
            self.inspect_cache.faces.remove(key);
        }
        state.hits = landed.hits;
        state.sample = Some(answer.clone());
        state.point = Some(at);
        state.focus_face = None;
        // The passes stay beside a plain click. A pixel is asked about in Why.
        if state.lens != 2 || shift {
            state.lens = usize::from(shift || !matches!(&landed.hop, Address::Other { rest, .. } if rest.starts_with("face/")));
        }
        state.landed = Some(landed.hop.clone());
        state.note = None;
        // A tool pick stays beside the running picture. Direct address
        // navigation and picks outside World keep their chain behaviour.
        if self.world_tool() != crate::app::world_tool::WorldTool::Inspect {
            self.hop_to(landed.hop, "primary");
        }
    }

    /// The soup of BSP `bsp`'s clusters, or of the definition a placement
    /// of instanced geometry is of.
    pub fn level_soup(&mut self, bsp: u16, placement: Option<u16>) -> Result<Arc<LevelSoup>, String> {
        self.inspect_sync();
        if let Some(s) = self.inspect_cache.soups.get(&(bsp, placement)) {
            return Ok(s.clone());
        }
        let groups = self.bsp_groups();
        let group = groups.get(usize::from(bsp)).ok_or_else(|| format!("the open level has no BSP {bsp}"))?;
        let source = self.session.source().cloned().ok_or("no level is open")?;
        let mut map = source.open().map_err(|e| e.to_string())?;
        let mut raw = RawFiles::open(&source).map_err(|e| e.to_string())?;
        let mut session = GeometrySession::new();
        let mut level = LevelSoup { source: Source::default(), spans: Vec::new() };
        match placement {
            None => {
                for row in &group.clusters {
                    let s = read_target(&mut session, &mut map, &mut raw, row.target)?;
                    append(&mut level, Area::Cluster(row.target.index as u16), s);
                }
            }
            Some(p) => {
                let render =
                    ::tags::structure::StructureRender::read(&mut map, group.tag).map_err(|e| e.to_string())?;
                let definition = render
                    .instances
                    .get(usize::from(p))
                    .ok_or_else(|| format!("BSP {bsp} has no instance {p}"))?
                    .definition;
                let row = group
                    .instances
                    .iter()
                    .find(|r| i32::from(definition) == r.target.index as i32)
                    .ok_or_else(|| format!("instance {p}'s definition {definition} has no geometry"))?;
                let s = read_target(&mut session, &mut map, &mut raw, row.target)?;
                append(&mut level, Area::Instance(p), s);
            }
        }
        let level = Arc::new(level);
        self.inspect_cache.soups.insert((bsp, placement), level.clone());
        Ok(level)
    }

    /// The face at `rest` (`face/...`), explained from the open level and,
    /// when the last pick named it, from that pick's `bary` and `vertices`.
    pub fn explain_face(&mut self, rest: &str) -> Result<Explained, String> {
        self.explain_face_with(rest, None)
    }

    /// [`Self::explain_face`] with a pick's row given, which is not kept.
    pub fn explain_face_with(&mut self, rest: &str, hit: Option<Value>) -> Result<Explained, String> {
        self.inspect_sync();
        let key = format!("game:{rest}");
        if hit.is_none()
            && let Some(done) = self.inspect_cache.faces.get(&key)
        {
            return done.clone();
        }
        let done = FaceAddr::parse(rest).and_then(|f| {
            let placement = match f.area {
                Area::Instance(p) => Some(p),
                Area::Cluster(_) => None,
            };
            let level = self.level_soup(f.bsp, placement)?;
            explain(&level, &f, hit.as_ref().or_else(|| self.pairing.inspect.hits.get(&key)))
        });
        if hit.is_none() {
            self.inspect_cache.faces.insert(key, done.clone());
        }
        done
    }

    /// Keep the rest of the Problems drawer intact, even when the read fails.
    pub(crate) fn check_face_seams(&mut self) -> Result<usize, String> {
        use crate::api::checks::Severity;
        let findings = self.level_seams(None, None)?;
        let count = findings.len();
        let rows = findings.into_iter().map(|(f, at)| super::problems::Problem {
            source: "check",
            area: "geometry.seams".into(),
            code: format!("geometry.seams.{}", f.kind.name()),
            severity: if severity(f.kind) == "warning" { Severity::Warning } else { Severity::Note },
            message: crate::plain::told(&f.why),
            target: at.unwrap_or_default(),
            asset: None, path: None, field: None, at: None, tool: None,
        }).collect();
        self.problems.replace_rows("geometry.seams", rows);
        self.problems.checked = true;
        self.frame.drawer = Some(super::frame::Drawer::Problems);
        Ok(count)
    }

    /// Every seam finding of the open level's BSPs (one by `bsp`), as rows:
    /// the finding, and the address of the face it is on.
    pub fn level_seams(&mut self, bsp: Option<u16>, area: Option<Area>) -> Result<Vec<(Finding, Option<String>)>, String> {
        if self.session.source().is_none() {
            return Err("no level is open".into());
        }
        let count = self.bsp_groups().len() as u16;
        let bsps: Vec<u16> = match bsp {
            Some(b) if b < count => vec![b],
            Some(b) => return Err(format!("BSP {b} is missing from this level ({count} BSPs)")),
            None => (0..count).collect(),
        };
        let tol = Tolerances::default();
        let mut out = Vec::new();
        for b in bsps {
            let level = self.level_soup(b, None)?;
            for f in seams::analyse(&level.soup(), &tol) {
                if area.is_some_and(|a| level.area_of(f.triangle) != Some(a)) {
                    continue;
                }
                let at = level.address_of(b, f.triangle).map(|a| a.address().to_string());
                out.push((f, at));
            }
        }
        Ok(out)
    }
}

/// Hold `e` as the explanation of its own address, as the lens finds it.
#[cfg(test)]
impl App {
    pub(crate) fn seed_face(&mut self, e: Explained) {
        self.inspect_sync();
        self.inspect_cache.faces.insert(e.address.clone(), Ok(e));
    }
}

#[cfg(test)]
pub(crate) mod tests;
