//! Guilty Spark's own model and the sound he flies with, read from the
//! person's own disc when he is first drawn (docs/apps/studio/spark.md, "His
//! model"): from Halo 1, else from Halo 2 ([`halo2`]). They are kept in
//! memory alone: nothing of them is written, bundled or sent. With neither
//! here, or none that has him, the reason is kept for Settings and he is the
//! ball of `spark_portrait::ball`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use cmd_import::Kind;
use h1_assets::models::h1;
use h1_map::bitmap::Bitmap;
use spark_portrait::{Him, METAL, Rgba, Vertex};
use h1_map::{Group, H1Map, TagId as H1Tag};
use h1_view::art::{self, H1Blend, H1Picture};
use h1_view::view::H1Source;

use super::App;
use super::spark_sound::Hum;

mod halo2;

/// Him, and his sound or why he has none.
type Whole = (Him, Result<Hum, String>);

/// The levels he is in, by their files, the one he is met on first.
const LEVELS: [&str; 5] = ["c10", "c20", "c40", "d20", "d40"];
/// His render model's tag: the end of its path.
const TAG: &str = "characters\\monitor\\monitor";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Game {
    Halo1,
    Halo2,
}

/// The discs and folders he can be read from.
#[derive(Clone, Debug, Default, PartialEq)]
struct Sources {
    halo1: Option<PathBuf>,
    /// The open one first.
    halo2: Vec<PathBuf>,
}

/// Who he is, with the game he was read from.
struct Found<T> {
    game: Game,
    him: T,
    /// Why he is not the first choice's.
    passed: Vec<String>,
}

type Read = Result<Found<Whole>, String>;

/// Who he is now: not known yet, himself, or the ball and why.
#[derive(Default)]
enum Is {
    #[default]
    Unread,
    Himself(Game, Arc<Him>),
    Ball(String),
}

#[derive(Default)]
pub(crate) struct Slot {
    /// What he was last read from.
    from: Sources,
    reading: Option<Receiver<Read>>,
    is: Is,
    hum: Option<Arc<Hum>>,
    /// Why he is silent although he is himself.
    silent: Option<String>,
}

impl Slot {
    /// Why he is the ball, or nothing while he is himself or is being read.
    pub(crate) fn why(&self) -> Option<&str> {
        match &self.is {
            Is::Ball(why) if !self.reads() => Some(why),
            _ => None,
        }
    }

    /// Why he makes no sound, for the ball and for a disc that has none.
    pub(crate) fn why_silent(&self) -> Option<&str> {
        self.why().map(|_| "It is read with his model, and there is none here").or(self.silent.as_deref())
    }

    /// The sound he flies with. The ball has none.
    pub(super) fn hum(&self) -> Option<Arc<Hum>> {
        self.hum.clone()
    }

    /// He is being read: who he is will be known in a moment.
    pub(crate) fn reads(&self) -> bool {
        self.reading.is_some()
    }

    fn himself(&self) -> Option<Arc<Him>> {
        match &self.is {
            Is::Himself(_, him) => Some(him.clone()),
            _ => None,
        }
    }

    /// Whether what there is `now` is a reason to read him again: any change
    /// while he is the ball, and a Halo 1 that came while he is Halo 2's.
    fn wants(&self, now: &Sources) -> bool {
        match self.is {
            Is::Unread => true,
            Is::Ball(_) => *now != self.from,
            Is::Himself(Game::Halo2, _) => now.halo1.is_some() && now.halo1 != self.from.halo1,
            Is::Himself(Game::Halo1, _) => false,
        }
    }

    /// Takes what was read. He stays who he is where that is no better.
    fn take(&mut self, read: Read) {
        let was = match self.is {
            Is::Himself(game, _) => Some(game),
            _ => None,
        };
        match read {
            Ok(found) if was != Some(found.game) => {
                let (him, hum) = found.him;
                self.is = Is::Himself(found.game, Arc::new(him));
                (self.hum, self.silent) = match hum {
                    Ok(hum) => (Some(Arc::new(hum)), None),
                    Err(why) => (None, Some(why)),
                };
            }
            Err(why) if was.is_none() => self.is = Is::Ball(why),
            _ => {}
        }
    }
}

impl App {
    /// His model once it is read. The first call begins to read it, beside
    /// the frames. What is opened since is read when it can be better
    /// ([`Slot::wants`]).
    pub(crate) fn spark_model(&mut self) -> Option<Arc<Him>> {
        if !self.spark.model.reads() && !matches!(self.spark.model.is, Is::Himself(Game::Halo1, _)) {
            let from = self.spark_sources();
            if self.spark.model.wants(&from) {
                match begin(from.clone()) {
                    Ok(reading) => self.spark.model.reading = Some(reading),
                    Err(why) => self.spark.model.take(Err(why)),
                }
                self.spark.model.from = from;
            }
        }
        let read = match self.spark.model.reading.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => return self.spark.model.himself(),
            Some(Ok(read)) => read,
            Some(Err(TryRecvError::Disconnected)) => Err("Reading him stopped before its end".to_owned()),
        };
        self.spark.model.reading = None;
        if let Ok(found) = &read {
            for why in &found.passed {
                self.log_only(format!("Guilty Spark: {why}"));
            }
        }
        self.spark.model.take(read);
        self.spark.model.himself()
    }

    /// The person's games he can be read from: the ones open, the ones ick
    /// found, or the ones the environment names.
    fn spark_sources(&self) -> Sources {
        let sources = self.content().map(|found| found.scan.sources.as_slice()).unwrap_or_default();
        let of = |kind: Kind| sources.iter().filter(move |s| s.kind == kind).map(|s| s.path.clone());
        let halo1 = self.halo1_source().map(|s| s.path().to_owned()).or_else(|| of(Kind::Halo1Xbox).next());
        let mut halo2 = self.halo2_sources();
        for path in of(Kind::Halo2Xbox) {
            if !halo2.contains(&path) {
                halo2.push(path);
            }
        }
        // A test reads no disc it did not open.
        if cfg!(test) {
            return Sources { halo1, halo2 };
        }
        if halo2.is_empty() {
            halo2.extend(editor_core::default_disc(None));
        }
        Sources { halo1: halo1.or_else(h1_view::view::default_source), halo2 }
    }
}

fn begin(from: Sources) -> Result<Receiver<Read>, String> {
    if from == Sources::default() {
        return Err(NONE.to_owned());
    }
    let (tx, rx) = channel();
    let read = move || {
        // Nobody waits any more when the window closed.
        let _ = tx.send(first(&from, read, halo2::read));
    };
    let thread = std::thread::Builder::new().name("studio-spark-model".into()).spawn(read);
    thread.map(|_| rx).map_err(|why| format!("Reading him did not start: {why}"))
}

const NONE: &str = "No Halo 1 or Halo 2 disc or folder is on this computer";

/// Him from the first of `from` that has him, Halo 1 before Halo 2, or why
/// none does.
fn first<T>(from: &Sources, halo1: impl Fn(&Path) -> Result<T, String>, halo2: impl Fn(&Path) -> Result<T, String>) -> Result<Found<T>, String> {
    let mut passed = Vec::new();
    if let Some(path) = &from.halo1 {
        match halo1(path) {
            Ok(him) => return Ok(Found { game: Game::Halo1, him, passed }),
            Err(why) => passed.push(why),
        }
    }
    for path in &from.halo2 {
        match halo2(path) {
            Ok(him) => return Ok(Found { game: Game::Halo2, him, passed }),
            Err(why) => passed.push(why),
        }
    }
    Err(if passed.is_empty() { NONE.to_owned() } else { passed.join(". ") })
}

fn read(from: &Path) -> Result<Whole, String> {
    let source = H1Source::open(from).map_err(|e| format!("{} did not open: {e:#}", from.display()))?;
    let names = source.map_names();
    let mut why = "This Halo 1 has none of the levels he is in".to_owned();
    for level in LEVELS {
        let Some(name) = names.iter().find(|n| n.eq_ignore_ascii_case(level)) else { continue };
        match in_level(&source, name) {
            Ok(whole) => return Ok(whole),
            Err(e) => why = format!("{name}: {e}"),
        }
    }
    Err(why)
}

fn in_level(source: &H1Source, name: &str) -> Result<Whole, String> {
    let map = source.open_map(name).map_err(|e| format!("{e:#}"))?;
    let him = monitor(&map)?;
    Ok((him, Hum::read(&map).ok_or_else(|| "This Halo 1 has no sound of his".to_owned())))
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

    fn him(size: f32) -> Him {
        Him { middle: [size; 3], ..spark_portrait::ball() }
    }

    fn sources(halo1: Option<&str>, halo2: &[&str]) -> Sources {
        Sources { halo1: halo1.map(PathBuf::from), halo2: halo2.iter().map(PathBuf::from).collect() }
    }

    fn found(game: Game, size: f32) -> Read {
        Ok(Found { game, him: (him(size), Err("no sound".to_owned())), passed: Vec::new() })
    }

    /// Whose he is, where a path that starts with `no` does not have him.
    fn picked(from: &Sources) -> Result<(Game, PathBuf, usize), String> {
        let has = |path: &Path| match path.to_string_lossy() {
            name if name.starts_with("no") => Err(format!("{name} has none")),
            _ => Ok(path.to_owned()),
        };
        first(from, has, has).map(|f| (f.game, f.him, f.passed.len()))
    }

    #[test]
    fn with_no_disc_he_is_the_ball_and_settings_says_why() {
        let mut app = App::default();
        assert!(app.spark_model().is_none());
        assert!(app.spark.model.why().is_some_and(|why| why.contains("No Halo 1 or Halo 2")));
        assert!(app.spark.model.why_silent().is_some());
    }

    #[test]
    fn halo_1_is_first_then_each_halo_2_and_every_reason_is_said() {
        assert_eq!(picked(&sources(Some("one"), &["two"])), Ok((Game::Halo1, "one".into(), 0)));
        assert_eq!(picked(&sources(None, &["two", "three"])), Ok((Game::Halo2, "two".into(), 0)));
        assert_eq!(picked(&sources(Some("no1"), &["no2", "three"])), Ok((Game::Halo2, "three".into(), 2)));
        assert_eq!(picked(&sources(Some("no1"), &["no2"])), Err("no1 has none. no2 has none".to_owned()));
        assert_eq!(picked(&Sources::default()), Err(NONE.to_owned()));
    }

    #[test]
    fn he_is_read_again_only_where_that_can_be_better() {
        let mut slot = Slot::default();
        let [none, two, both] = [sources(None, &[]), sources(None, &["two"]), sources(Some("one"), &["two"])];
        assert!(slot.wants(&none));
        slot.take(Err("nothing here".to_owned()));
        assert_eq!(slot.why(), Some("nothing here"));
        assert!(!slot.wants(&none) && slot.wants(&two));

        slot.from = two.clone();
        slot.take(found(Game::Halo2, 2.0));
        assert_eq!((slot.why(), slot.why_silent()), (None, Some("no sound")));
        assert!(!slot.wants(&two) && !slot.wants(&sources(None, &["three"])) && slot.wants(&both));

        // That Halo 1 did not have him: he stays the very same.
        let was = slot.himself().unwrap();
        slot.from = both.clone();
        slot.take(found(Game::Halo2, 3.0));
        slot.take(Err("gone".to_owned()));
        assert!(Arc::ptr_eq(&was, &slot.himself().unwrap()) && slot.why().is_none());
        assert!(!slot.wants(&both));

        slot.take(found(Game::Halo1, 1.0));
        assert_eq!(slot.himself().unwrap().middle, [1.0; 3]);
        assert!(!slot.wants(&none) && !slot.wants(&sources(Some("other"), &[])));
    }

    #[test]
    #[ignore = "needs a Halo 1 disc: H1_ISO or H1_MAP_DIR"]
    fn he_is_read_from_the_disc() {
        let (him, hum) = read(&h1_view::view::default_source().expect("a Halo 1 disc")).unwrap();
        assert!(hum.is_ok(), "{:?}", hum.err());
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
