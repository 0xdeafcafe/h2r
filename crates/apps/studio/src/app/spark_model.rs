//! Guilty Spark's own model, read from the person's Halo 1 when he is first
//! drawn (docs/apps/studio/spark.md, "His model"). It is kept in memory
//! alone: nothing of it is written, bundled or sent. With no Halo 1 here,
//! or none that has him, the reason is kept for Settings and he is the ball
//! of `spark_motion::monitor`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use h1_assets::models::h1;
use h1_map::bitmap::Bitmap;
use h1_map::{Group, H1Map, TagId as H1Tag};
use h1_view::art::{self, H1Blend};
use h1_view::view::H1Source;
use native_render::gpu::Image;
use native_render::model::{Model, ModelDraw, ModelVertex, NodeMatrix};
use native_render::world::Aabb;
use scenario_edit::native_view::NativeModel;
use scenario_edit::native_view::preview::Piece;

use super::App;

/// The levels he is in, by their files, the one he is met on first.
const LEVELS: [&str; 5] = ["c10", "c20", "c40", "d20", "d40"];
/// His render model's tag: the end of its path.
const TAG: &str = "characters\\monitor\\monitor";

pub(crate) struct Monitor {
    pub piece: Arc<Piece>,
    /// The middle he turns about: his root bone.
    pub middle: [f32; 3],
}

#[derive(Default)]
enum State {
    #[default]
    Unread,
    Reading(Receiver<Result<Monitor, String>>),
    Read(Result<Arc<Monitor>, String>),
}

#[derive(Default)]
pub(crate) struct Slot {
    /// The disc or folder the state is of.
    from: Option<PathBuf>,
    state: State,
}

impl Slot {
    /// Why he is the ball, or nothing while he is himself or is being read.
    pub(crate) fn why(&self) -> Option<&str> {
        match &self.state {
            State::Read(Err(why)) => Some(why),
            _ => None,
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// His model once it is read. The first call begins to read it, beside
    /// the frames; another Halo 1 opened since is read in its place only
    /// when there was none.
    pub(crate) fn spark_model(&mut self) -> Option<Arc<Monitor>> {
        let has = matches!(self.spark.model.state, State::Reading(_) | State::Read(Ok(_)));
        if !has {
            let from = self.spark_halo1();
            if matches!(self.spark.model.state, State::Unread) || from != self.spark.model.from {
                self.spark.model.state = begin(from.as_deref());
                self.spark.model.from = from;
            }
        }
        let slot = &mut self.spark.model;
        if let State::Reading(rx) = &slot.state {
            let read = match rx.try_recv() {
                Ok(read) => read,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => Err("Reading him from Halo 1 stopped".to_owned()),
            };
            slot.state = State::Read(read.map(Arc::new));
        }
        match &slot.state {
            State::Read(Ok(him)) => Some(him.clone()),
            _ => None,
        }
    }

    /// The person's Halo 1: the one open, one ick found, or the one the
    /// environment names.
    fn spark_halo1(&self) -> Option<PathBuf> {
        use cmd_import::Kind;
        let open = self.halo1_source().map(|s| s.path().to_owned());
        let found = || {
            let sources = &self.content()?.scan.sources;
            sources.iter().find(|s| s.kind == Kind::Halo1Xbox).map(|s| s.path.clone())
        };
        // A test reads no disc it did not open.
        open.or_else(found).or_else(|| if cfg!(test) { None } else { h1_view::view::default_source() })
    }
}

fn begin(from: Option<&Path>) -> State {
    let Some(from) = from.map(Path::to_owned) else {
        return State::Read(Err("No Halo 1 disc or folder is on this computer".to_owned()));
    };
    let (tx, rx) = channel();
    let read = move || {
        // Nobody waits any more when the window closed.
        let _ = tx.send(read(&from));
    };
    match std::thread::Builder::new().name("studio-spark-model".into()).spawn(read) {
        Ok(_) => State::Reading(rx),
        Err(why) => State::Read(Err(format!("Reading him from Halo 1 did not start: {why}"))),
    }
}

fn read(from: &Path) -> Result<Monitor, String> {
    let source = H1Source::open(from).map_err(|e| format!("{} did not open: {e:#}", from.display()))?;
    let names = source.map_names();
    let mut why = "This Halo 1 has none of the levels he is in".to_owned();
    for level in LEVELS {
        let Some(name) = names.iter().find(|n| n.eq_ignore_ascii_case(level)) else { continue };
        match source.open_map(name).map_err(|e| format!("{e:#}")).and_then(|map| monitor(&map)) {
            Ok(him) => return Ok(him),
            Err(e) => why = format!("{name}: {e}"),
        }
    }
    Err(why)
}

fn monitor(map: &H1Map) -> Result<Monitor, String> {
    let is = |g: Group| g == Group::new(b"mode") || g == Group::new(b"mod2");
    let tag = map.tags().iter().find(|t| is(t.group) && t.name.to_ascii_lowercase().ends_with(TAG))
        .ok_or("he is not in this level")?;
    map.tag_data(tag).map_err(|e| e.to_string())?;
    let read = h1::Model::read(map, tag.data_address).map_err(|e| e.to_string())?;
    let middle = read.nodes.first().map_or([0.0; 3], |n| n.translation);
    let (model, looks) = whole(map, &read)?;
    let mut native = NativeModel::of_model(map::TagId(0), model);
    let mut untextured = Vec::new();
    for (material, base) in looks {
        match base.and_then(|base| picture(map, base)) {
            Some(image) => native = native.with_base(material, image),
            None => untextured.push(material),
        }
    }
    let piece = Piece {
        model: native,
        mode: map::TagId(0),
        untextured,
        picked: Vec::new(),
        left_off: Vec::new(),
        skeleton: Vec::new(),
        node_names: Vec::new(),
    };
    Ok(Monitor { piece: Arc::new(piece), middle })
}

fn picture(map: &H1Map, base: H1Tag) -> Option<Image> {
    let bitmap = Bitmap::read(map, map.tag(base).ok()?).ok()?;
    let read = art::picture(map, &bitmap, 0)?;
    Some(Image::from_rgba(read.width, read.height, read.rgba, Vec::new()))
}

/// The best detail of each region's first look as one stiff model, and the
/// base map of each material. His see-through parts are left out: the light
/// in his eye is drawn over him.
fn whole(map: &H1Map, read: &h1::Model) -> Result<(Model, Vec<(u16, Option<H1Tag>)>), String> {
    let mut out = Model { inverse_binds: vec![NodeMatrix::IDENTITY], ..Model::default() };
    let mut looks: Vec<(u16, Option<H1Tag>)> = Vec::new();
    let mut parts = Vec::new();
    for region in &read.regions {
        let best = region.permutations.first().and_then(|p| p.lods.iter().rev().find_map(|&n| usize::try_from(n).ok()));
        let Some(geometry) = best.and_then(|n| read.geometries.get(n)) else { continue };
        parts.extend(&geometry.parts);
    }
    parts.sort_by_key(|p| p.shader);
    for part in parts {
        let Some((material, shader)) = u16::try_from(part.shader).ok().and_then(|m| Some((m, read.shaders.get(usize::from(m))?))) else {
            continue;
        };
        let look = art::shader_look(map, shader.tag);
        if look.is_some_and(|l| l.blend == H1Blend::Translucent) {
            continue;
        }
        let first = out.vertices.len() as u32;
        let count = part.vertices.len();
        out.vertices.extend(part.vertices.iter().map(|v| ModelVertex {
            position: v.position,
            uv: v.texcoord,
            normal: v.normal,
            nodes: [0; 4],
            weights: [1.0, 0.0, 0.0, 0.0],
        }));
        let from = out.indices.len();
        for triangle in h1::strip_triangles(&part.strip) {
            if triangle.iter().all(|&i| usize::from(i) < count) {
                out.indices.extend(triangle.map(|i| first + u32::from(i)));
            }
        }
        out.draws.push(ModelDraw { material, first_index: from as u32, index_count: (out.indices.len() - from) as u32 });
        if !looks.iter().any(|(m, _)| *m == material) {
            looks.push((material, look.and_then(|l| l.base)));
        }
    }
    if out.indices.is_empty() {
        return Err("his model has nothing to draw".to_owned());
    }
    let ends = |pick: fn(f32, f32) -> f32, from: f32| {
        out.vertices.iter().fold([from; 3], |at, v| std::array::from_fn(|i| pick(at[i], v.position[i])))
    };
    out.bounds = Some(Aabb { min: ends(f32::min, f32::INFINITY), max: ends(f32::max, f32::NEG_INFINITY) });
    Ok((out, looks))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_no_halo_1_he_is_the_ball_and_settings_says_why() {
        let mut app = App::default();
        assert!(app.spark_model().is_none());
        assert!(app.spark.model.why().is_some_and(|why| why.contains("No Halo 1")));
    }

    #[test]
    #[ignore = "needs a Halo 1 disc: H1_ISO or H1_MAP_DIR"]
    fn he_is_read_from_the_disc() {
        let him = read(&h1_view::view::default_source().expect("a Halo 1 disc")).unwrap();
        let model = &him.piece.model.model;
        assert!(model.indices.len() > 300, "{} indices", model.indices.len());
        assert!(him.piece.untextured.is_empty(), "{:?} have no picture", him.piece.untextured);
        let (min, max) = him.piece.bounds().unwrap();
        assert!((0..3).all(|i| max[i] - min[i] < 0.4), "he is not a small ball: {min:?} {max:?}");
    }
}
