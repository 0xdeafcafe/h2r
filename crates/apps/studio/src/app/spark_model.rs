//! Guilty Spark's own model, read from the person's Halo 1 when he is first
//! drawn (docs/apps/studio/spark.md, "His model"), and the sound he flies
//! with. They are kept in memory alone: nothing of them is written, bundled or
//! sent. With no Halo 1 here,
//! or none that has him, the reason is kept for Settings and he is the ball
//! of `spark_portrait::ball`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use h1_assets::models::h1;
use h1_map::bitmap::Bitmap;
use spark_portrait::{Him, METAL, Rgba, Vertex};
use h1_map::{Group, H1Map, TagId as H1Tag};
use h1_view::art::{self, H1Blend, H1Picture};
use h1_view::view::H1Source;

use super::App;
use super::spark_sound::Hum;

/// Him, and his sound where the disc has it.
type Whole = (Him, Option<Hum>);

/// The levels he is in, by their files, the one he is met on first.
const LEVELS: [&str; 5] = ["c10", "c20", "c40", "d20", "d40"];
/// His render model's tag: the end of its path.
const TAG: &str = "characters\\monitor\\monitor";

#[derive(Default)]
enum State {
    #[default]
    Unread,
    Reading(Receiver<Result<Whole, String>>),
    Read(Result<Arc<Him>, String>),
}

#[derive(Default)]
pub(crate) struct Slot {
    /// The disc or folder the state is of.
    from: Option<PathBuf>,
    state: State,
    hum: Option<Arc<Hum>>,
}

impl Slot {
    /// Why he is the ball, or nothing while he is himself or is being read.
    pub(crate) fn why(&self) -> Option<&str> {
        match &self.state {
            State::Read(Err(why)) => Some(why),
            _ => None,
        }
    }

    /// The sound he flies with. The ball has none.
    pub(super) fn hum(&self) -> Option<Arc<Hum>> {
        self.hum.clone()
    }

    /// He is being read: who he is will be known in a moment.
    pub(crate) fn reads(&self) -> bool {
        matches!(self.state, State::Reading(_))
    }
}

impl App {
    /// His model once it is read. The first call begins to read it, beside
    /// the frames; another Halo 1 opened since is read in its place only
    /// when there was none.
    pub(crate) fn spark_model(&mut self) -> Option<Arc<Him>> {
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
            slot.state = State::Read(read.map(|(him, hum)| {
                slot.hum = hum.map(Arc::new);
                Arc::new(him)
            }));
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

fn read(from: &Path) -> Result<Whole, String> {
    let source = H1Source::open(from).map_err(|e| format!("{} did not open: {e:#}", from.display()))?;
    let names = source.map_names();
    let mut why = "This Halo 1 has none of the levels he is in".to_owned();
    for level in LEVELS {
        let Some(name) = names.iter().find(|n| n.eq_ignore_ascii_case(level)) else { continue };
        match source.open_map(name).map_err(|e| format!("{e:#}")).and_then(|map| Ok((monitor(&map)?, Hum::read(&map)))) {
            Ok(whole) => return Ok(whole),
            Err(e) => why = format!("{name}: {e}"),
        }
    }
    Err(why)
}

fn monitor(map: &H1Map) -> Result<Him, String> {
    let is = |g: Group| g == Group::new(b"mode") || g == Group::new(b"mod2");
    let tag = map.tags().iter().find(|t| is(t.group) && t.name.to_ascii_lowercase().ends_with(TAG))
        .ok_or("he is not in this level")?;
    map.tag_data(tag).map_err(|e| e.to_string())?;
    let read = h1::Model::read(map, tag.data_address).map_err(|e| e.to_string())?;
    let middle = read.nodes.first().map_or([0.0; 3], |n| n.translation);
    let (shader, vertices, indices) = whole(map, &read)?;
    let base = art::shader_look(map, shader).and_then(|l| l.base).and_then(|base| flat(map, base)).ok_or("his skin does not read")?;
    let [sorts, cube] = art::mirror_maps(map, shader).ok_or("his shader has no mirror")?;
    let sorts = flat(map, sorts).ok_or("the map of what shines on him does not read")?;
    let cube = map.tag(cube).ok().and_then(|tag| Bitmap::read(map, tag).ok()).and_then(|b| art::cube(map, &b));
    let room = cube.ok_or("what he mirrors does not read")?.map(pixels);
    Ok(Him { vertices, indices, middle, base, sorts, room, mirror: METAL })
}

fn pixels(picture: H1Picture) -> Rgba {
    Rgba { size: [picture.width, picture.height], bytes: picture.rgba }
}

fn flat(map: &H1Map, tag: H1Tag) -> Option<Rgba> {
    let bitmap = Bitmap::read(map, map.tag(tag).ok()?).ok()?;
    art::picture(map, &bitmap, 0).map(pixels)
}

/// The best detail of each region's first look as one stiff model, and its
/// shader: the one most of him has. His see-through parts are left out, for
/// the light in his eye is drawn anew.
fn whole(map: &H1Map, read: &h1::Model) -> Result<(H1Tag, Vec<Vertex>, Vec<u32>), String> {
    let mut parts = Vec::new();
    for region in &read.regions {
        let best = region.permutations.first().and_then(|p| p.lods.iter().rev().find_map(|&n| usize::try_from(n).ok()));
        let Some(geometry) = best.and_then(|n| read.geometries.get(n)) else { continue };
        parts.extend(geometry.parts.iter().filter_map(|part| {
            let shader = read.shaders.get(usize::try_from(part.shader).ok()?)?.tag;
            let solid = art::shader_look(map, shader).is_none_or(|l| l.blend != H1Blend::Translucent);
            solid.then_some((shader, part))
        }));
    }
    let shader = parts.iter().max_by_key(|(_, part)| part.vertices.len()).ok_or("his model has nothing to draw")?.0;
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for (_, part) in parts.iter().filter(|(of, _)| *of == shader) {
        let first = vertices.len() as u32;
        let count = part.vertices.len();
        vertices.extend(part.vertices.iter().map(|v| Vertex { position: v.position, normal: v.normal, uv: v.texcoord }));
        for triangle in h1::strip_triangles(&part.strip) {
            if triangle.iter().all(|&i| usize::from(i) < count) {
                indices.extend(triangle.map(|i| first + u32::from(i)));
            }
        }
    }
    if indices.is_empty() {
        return Err("his model has nothing to draw".to_owned());
    }
    Ok((shader, vertices, indices))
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
        let (him, hum) = read(&h1_view::view::default_source().expect("a Halo 1 disc")).unwrap();
        assert!(hum.is_some(), "he has no sound");
        assert!(him.indices.len() > 300, "{} indices", him.indices.len());
        let far = him.vertices.iter().map(|v| (0..3).map(|i| (v.position[i] - him.middle[i]).powi(2)).sum::<f32>().sqrt());
        let far = far.fold(0.0, f32::max);
        assert!((0.08..0.16).contains(&far), "he reaches {far} from his middle");
        // Some of him is a mirror, and some of him shines.
        let most = |c: usize| him.sorts.bytes.iter().skip(c).step_by(4).max().copied();
        assert!(most(0) > Some(150) && most(1) > Some(150), "{:?} {:?}", most(0), most(1));
        assert!(him.room.iter().all(|face| face.size == him.room[0].size && face.size[0] == face.size[1]));
    }
}
