//! A map's own sky in its build (docs/apps/studio/water-and-sky.md): the
//! package's sky document drawn to the dome's picture, and its light as the
//! lightmap's and the sky tag's.
//!
//! | In the package, `sources/<map>/` | Is |
//! |---|---|
//! | [`FILE`] | the document (`sky_edit::Sky`), as JSON |
//! | [`PICTURES`]`/<name>.png` | the pictures it names: its backdrop, and the art on its bodies, its ring and its pieces |
//! | [`PICTURES`]`/<name>.glb` | the meshes of the map's own among its pieces |
//! | [`WORN_FILE`] | what the map was last built with ([`Worn`]); the build writes it |
//!
//! The document is in linear light. The game multiplies a texture's bytes by
//! the lightmap's, so [`dress`] turns the light into the levels at which a
//! face in the sun and one in the shade look as the document has them.

use std::collections::BTreeMap;
use std::io::{Read, Seek};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use content_kit::stage::layout::{Dome, DomeFog, Lights, Sun};
use content_kit::stage::texture::Image;
use content_kit::stage::timing;
use map::{Map, ResourceFile};
use serde::{Deserialize, Serialize};
use sky_edit::{Art, Cut, Panorama, Pictures, Ramp, Ramps, Sky};
use skybox::carried::Carried;
use skybox::{Cutter, Files, Held};
use tag_repo_build::extract::{MapSource, SharedFiles};
use tags::repo::TagSource;
use tags::schema::Schema;

use crate::build::SHARED;
use crate::disc::{Disc, Whole};
use crate::{Error, Result, progress};

/// The document.
pub const FILE: &str = "sky.json";
/// The folder of the pictures it names.
pub const PICTURES: &str = "sky";
/// What the map was last built with.
pub const WORN_FILE: &str = "sky-worn.json";
/// Rows of the dome's picture: the largest a bitmap of the kit has is twice
/// as wide.
pub const ROWS: usize = 1024;
/// The lowest a sky tag's light stands, in degrees: the lightmap takes none
/// from under the ground.
const LOWEST: f32 = 1.0;
/// The weakest light a layout takes, for a sky with no lamp.
const WEAKEST: f32 = 1e-3;

/// The light a sky gives a map, as a layout has it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lamp {
    /// Degrees counter-clockwise from +x.
    pub azimuth: f32,
    /// Degrees over the horizon, [`LOWEST`] or more.
    pub up: f32,
    /// The largest part 1.
    pub colour: [f32; 3],
    /// What a face square to it gets over one in the shade.
    pub power: f32,
    /// What a face looking up gets in the shade.
    pub fill: [f32; 3],
}

/// What a map was built with, beside it in the package.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Worn {
    /// SHA-256 over the picture, the pieces, the light, the fog, the clouds
    /// with depth and what falls.
    pub key: String,
    pub hour: f32,
    pub lamp: Lamp,
}

/// A sky ready for a build: `Template::worn`.
#[derive(Clone, Debug, PartialEq)]
pub struct Dressed {
    pub dome: Dome,
    /// The document and its files, of a sky with more to it than a dome, its
    /// pieces or its clouds, until those are made ([`Dressed::cut`]).
    pub parts: Option<Arc<(Sky, Arc<Files>)>>,
    pub worn: Worn,
    /// The source of the map's clouds with depth, once the painted ones they
    /// stand in for are made (`Sky::depth_source`).
    pub clouds: Option<String>,
    /// The document, of a sky with any weather in it.
    pub falls: Option<Arc<Sky>>,
    /// The disc's weather it is made from ([`Dressed::cut`]).
    pub weather: Option<Arc<Carried>>,
    /// What of the document the build could not do, for the report.
    pub notes: Vec<String>,
}

/// The pictures a document names, decoded.
#[derive(Clone, Debug, Default)]
pub struct Loaded {
    pub backdrop: Option<Panorama>,
    pub art: BTreeMap<String, Art>,
    /// The files again as the pieces take them, and the meshes; of a sky with
    /// pieces in it.
    pub files: Arc<Files>,
    /// What is named and is not there, or cannot be read, and why.
    pub missing: Vec<String>,
}

impl Loaded {
    pub fn pictures(&self) -> Pictures<'_> {
        Pictures { backdrop: self.backdrop.as_ref(), art: Some(&self.art) }
    }
}

/// A linear level as the game's bytes have it, 1 at 1.
pub fn shown(v: f32) -> f32 {
    v.max(0.0).powf(1.0 / 2.2)
}

/// The document in `sources` (`sources/<map>` of a package), checked; `None`
/// when the map has none.
pub fn read(sources: &Path) -> Result<Option<Sky>> {
    let at = sources.join(FILE);
    let fail = |e: &dyn std::fmt::Display| Error::Sky(format!("{}: {e}", at.display()));
    let bytes = match hostfs::read(&at) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(fail(&e)),
    };
    let sky: Sky = serde_json::from_slice(&bytes).map_err(|e| fail(&e))?;
    sky.check().map_err(|e| fail(&e))?;
    Ok(Some(sky))
}

/// Writes `sky` in `sources` as the map's own.
pub(crate) fn write(sources: &Path, sky: &Sky) -> std::io::Result<()> {
    let text = serde_json::to_vec_pretty(sky).map_err(std::io::Error::other)?;
    content::store::write_atomic(&sources.join(FILE), &text)
}

/// What the map was last built with; `None` when it wore no sky of its own.
pub fn read_worn(sources: &Path) -> Option<Worn> {
    serde_json::from_slice(&hostfs::read(sources.join(WORN_FILE)).ok()?).ok()
}

/// The file of picture `name` in `sources`. A name that would leave the
/// folder is refused.
pub fn picture_file(sources: &Path, name: &str) -> Result<std::path::PathBuf> {
    file_of(sources, "picture", name, "png")
}

/// The file of mesh `name` in `sources`, refused as a picture's is.
pub fn mesh_file(sources: &Path, name: &str) -> Result<std::path::PathBuf> {
    file_of(sources, "mesh", name, "glb")
}

fn file_of(sources: &Path, what: &str, name: &str, ending: &str) -> Result<std::path::PathBuf> {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' ');
    if name.is_empty() || name.len() > 64 || !name.chars().all(plain) {
        return Err(Error::Sky(format!(
            "{what} {name:?}: 1 to 64 letters, digits, spaces, '-' and '_', with no ending"
        )));
    }
    Ok(sources.join(PICTURES).join(format!("{name}.{ending}")))
}

/// Reads and decodes the pictures `sky` names from `sources`.
pub fn load(sources: &Path, sky: &Sky) -> Loaded {
    let mut out = Loaded::default();
    let decode = |name: &str| -> std::result::Result<content_kit::texture::Rgba, String> {
        let at = picture_file(sources, name).map_err(|e| e.to_string())?;
        let bytes = hostfs::read(&at).map_err(|e| format!("{name}: {}: {e}", at.display()))?;
        content_kit::texture::decode(&bytes).map_err(|e| format!("{name}: {}: {e:#}", at.display()))
    };
    let wants = sky.wants();
    if let Some(name) = wants.backdrop {
        let read = decode(name).and_then(|p| {
            Panorama::from_rgba8(p.width as usize, p.height as usize, &p.pixels).map_err(|e| format!("{name}: {e}"))
        });
        match read {
            Ok(p) => out.backdrop = Some(p),
            Err(why) => out.missing.push(why),
        }
    }
    for name in wants.art {
        let read = decode(name).and_then(|p| {
            Art::from_rgba8(p.width as usize, p.height as usize, &p.pixels).map_err(|e| format!("{name}: {e}"))
        });
        match read {
            Ok(a) => {
                out.art.insert(name.to_owned(), a);
            }
            Err(why) => out.missing.push(why),
        }
    }
    if sky.pieces().next().is_some() {
        let files = files(sources, sky);
        for why in &files.missing {
            // A picture that is missing is said above.
            if !out.missing.iter().any(|said| starts_alike(said, why)) {
                out.missing.push(why.clone());
            }
        }
        out.files = Arc::new(files);
    }
    out
}

/// Whether two lines are about one file.
fn starts_alike(a: &str, b: &str) -> bool {
    a.split(": ").next() == b.split(": ").next()
}

/// The light of `sky` at `hour`, as a layout has it, and what of it no
/// layout takes.
pub fn lamp(sky: &Sky, hour: f32, pictures: Pictures<'_>) -> Result<(Lamp, Vec<String>)> {
    let now = sky.drawn(hour, 0.0, pictures).map_err(|e| Error::Sky(e.to_string()))?;
    let light = now.light();
    let mut notes = Vec::new();
    let fill = light.above.map(shown);
    let Some(lamp) = light.casts() else {
        notes.push("no sun and no moon are up: the map has the sky's own light and no shadows".into());
        return Ok((Lamp { azimuth: 0.0, up: 45.0, colour: [1.0; 3], power: WEAKEST, fill }, notes));
    };
    let [azimuth, up] = sky_edit::angles(lamp.way);
    if up < LOWEST {
        notes.push(format!(
            "the light stands {up:.1} degrees up; the lightmap takes none from under {LOWEST}, so it is baked from there"
        ));
    }
    let over: [f32; 3] = std::array::from_fn(|i| shown(lamp.colour[i] + light.above[i]) - shown(light.above[i]));
    let power = over.iter().copied().fold(0.0, f32::max);
    let colour = if power > WEAKEST { over.map(|v| (v / power).max(0.0)) } else { [1.0; 3] };
    Ok((Lamp { azimuth, up: up.clamp(LOWEST, 90.0), colour, power: power.max(WEAKEST), fill }, notes))
}

/// `sky` for a build, with the pictures it names. `eye` is where the fog is
/// taken: a player's eye where they start. The dome's picture has so many
/// rows, a power of two ([`ROWS`] for a map).
///
/// One for a map without pictures of its own is drawn once and kept: every
/// build of a map draws its sky, and few of them change it.
pub fn dress(sky: &Sky, loaded: &Loaded, eye: [f32; 3], rows: usize) -> Result<Dressed> {
    let make = || drawn(sky, loaded, eye, rows);
    if rows != ROWS || loaded.backdrop.is_some() || !loaded.art.is_empty() || !loaded.missing.is_empty() {
        return make();
    }
    kept(sky, eye, make)
}

/// A sky by its document's hash and the eye.
type Key = ([u8; 32], [u32; 3]);

/// The skies drawn last, and how many: 8 megabytes each.
static DRAWN: Mutex<Vec<(Key, Dressed)>> = Mutex::new(Vec::new());
const KEPT: usize = 4;

/// `sky` seen from `eye` as it was drawn before, or drawn by `make`.
fn kept(sky: &Sky, eye: [f32; 3], make: impl FnOnce() -> Result<Dressed>) -> Result<Dressed> {
    let text = serde_json::to_vec(sky).map_err(|e| Error::Sky(e.to_string()))?;
    let key = (tags::repo::sha256(&text), eye.map(f32::to_bits));
    let all = || DRAWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, had)) = all().iter().find(|(k, _)| *k == key) {
        return Ok(had.clone());
    }
    let made = make()?;
    let mut all = all();
    if all.len() >= KEPT {
        all.remove(0);
    }
    all.push((key, made.clone()));
    Ok(made)
}

fn drawn(sky: &Sky, loaded: &Loaded, eye: [f32; 3], rows: usize) -> Result<Dressed> {
    let fail = |e: sky_edit::Error| Error::Sky(e.to_string());
    let hour = sky.day.hour(0.0);
    let (lamp, mut notes) = lamp(sky, hour, loaded.pictures())?;
    notes.extend(loaded.missing.iter().map(|why| format!("a picture is missing, and what names it is plain: {why}")));
    let now = sky.drawn(hour, 0.0, loaded.pictures()).map_err(fail)?;
    let picture = now.panorama(rows, true).map_err(fail)?;
    let picture = Image { width: picture.width() as u32, height: picture.height() as u32, pixels: picture.to_rgba8() };
    let built = |r: Ramp| DomeFog {
        colour: r.colour.map(|v| shown(v).min(1.0)),
        thickest: r.thickest.clamp(0.0, 1.0),
        starts: r.starts.max(0.0),
        full: r.full.max(r.starts + 1.0),
    };
    let Ramps { near, beyond } = sky.air(hour, eye).ramps(eye, &now);
    let (fog, beyond) = (near.map(built), beyond.map(built));
    let haze = now.light().horizon.map(|v| shown(v).min(1.0));
    let mut text = Vec::with_capacity(picture.pixels.len() + 256);
    text.extend_from_slice(&picture.pixels);
    text.extend_from_slice(format!("{haze:?} {fog:?} {lamp:?}").as_bytes());
    if let Some(beyond) = beyond {
        text.extend_from_slice(format!(" {beyond:?}").as_bytes());
    }
    let stand: Vec<_> = sky.pieces().map(|(layer, _)| layer).collect();
    if !stand.is_empty() {
        let of = (&stand, &sky.backdrop, sky.turn, sky.follows);
        text.extend(serde_json::to_vec(&of).map_err(|e| Error::Sky(e.to_string()))?);
    }
    if let Some(clouds) = sky.depth(hour) {
        text.extend_from_slice(format!(" {clouds:?}").as_bytes());
    }
    if workspace::weather_goes(sky) {
        let falls = workspace::falling(sky).0;
        text.extend_from_slice(format!(" {falls:?} {:?} {:?}", sky.weather, sky.wind).as_bytes());
    }
    let key = tags::repo::hex(&tags::repo::sha256(&text));
    let dome = Dome { picture: Arc::new(picture), sky: None, haze, fog, beyond };
    Ok(Dressed { dome, parts: None, worn: Worn { key, hour, lamp }, clouds: None, falls: None, weather: None, notes })
}

/// `bytes`, the map `map` as it is built, with the clouds with depth of the
/// template's sky in it. No tag of the map names them, so a build over the
/// last one has dropped them and they are laid each time.
pub(crate) fn lay_clouds(bytes: Vec<u8>, template: &crate::Template, map: &str) -> Result<Vec<u8>> {
    let Some(clouds) = template.worn.as_ref().and_then(|worn| worn.clouds.as_ref()) else { return Ok(bytes) };
    timing::starts(progress::CLOUDS);
    let built = workspace::lay_clouds(&bytes, map, clouds);
    built.map(|b| b.bytes).map_err(|why| Error::Sky(format!("its clouds with depth: {why}")))
}

/// `bytes`, the map `map` as it is built, with the weather of the
/// template's sky in it, and what the report says of it. The map's structure
/// is laid out anew by each build, so it is laid each time.
pub(crate) fn lay_weather(bytes: Vec<u8>, template: &crate::Template, map: &str) -> Result<(Vec<u8>, Vec<String>)> {
    let worn = template.worn.as_ref();
    let Some((worn, sky)) = worn.and_then(|w| Some((w, w.falls.as_ref()?))) else {
        return Ok((bytes, Vec::new()));
    };
    // Lightning alone needs none of the disc's tags.
    let none = Carried::default();
    let disc = worn.weather.as_deref().unwrap_or(&none);
    timing::starts(progress::CLOUDS);
    let built = workspace::lay_weather(&bytes, map, sky, disc).map_err(|why| Error::Sky(format!("its weather: {why}")))?;
    let Some(built) = built else { return Ok((bytes, Vec::new())) };
    let said = built.report.skipped.into_iter().chain(built.report.notes);
    Ok((built.bytes, said.map(|n| format!("sky: {n}")).collect()))
}

/// The tag of the disc the weather of `sky` is made from, with all it names.
fn weather(sky: &Sky, disc: &impl Disc) -> std::result::Result<Option<Carried>, String> {
    let Some((map, key)) = workspace::weather_source(sky) else { return Ok(None) };
    let mut shared = SharedFiles::default();
    let open = |name: &str| disc.open(name);
    let mut from = Opens { disc: &open, free: vec![&mut shared] }.open(map)?;
    let mut out = Carried::default();
    out.take(&mut from, &key).map_err(|e| e.to_string())?;
    Ok(Some(out))
}

/// The files `sky` names, read from `sources` for its pieces.
fn files(sources: &Path, sky: &Sky) -> Files {
    let mut out = Files::default();
    for (name, ending) in skybox::files::named(sky) {
        let read = || -> std::result::Result<Vec<u8>, String> {
            let at = file_of(sources, "file", &name, ending).map_err(|e| e.to_string())?;
            hostfs::read(&at).map_err(|e| format!("{}: {e}", at.display()))
        };
        let done = read().and_then(|bytes| {
            if ending == "glb" {
                let mesh = structure_import::sky::piece(&bytes).map_err(|e| e.to_string())?;
                out.meshes.insert(name.clone(), mesh);
            } else {
                let p = content_kit::texture::decode(&bytes).map_err(|e| format!("{e:#}"))?;
                let picture = skybox::Picture { width: p.width, height: p.height, rgba: p.pixels };
                out.pictures.insert(name.clone(), picture);
            }
            Ok(())
        });
        if let Err(why) = done {
            out.missing.push(format!("{name}: {why}"));
        }
    }
    out
}

/// How many maps the pieces of `sky` are cut from.
pub fn maps_of(sky: &Sky) -> usize {
    let mut names: Vec<&str> = Vec::new();
    for (_, piece) in sky.pieces() {
        if let Cut::Game(cut) = &piece.from
            && !names.contains(&&*cut.map)
        {
            names.push(&cut.map);
        }
    }
    names.len()
}

/// Gives `with` the maps of `disc`, each read whole and opened when it is
/// first asked for, beside a sky's own files. So many maps at the most: each
/// has the shared ones for itself.
pub fn with_sources<T>(
    most: usize,
    files: &Files,
    disc: &dyn Fn(&str) -> std::result::Result<Vec<u8>, String>,
    with: impl FnOnce(&mut dyn skybox::Sources) -> T,
) -> T {
    // The shared ones are read once for all of the maps.
    let disc = Whole::new(disc);
    with_files(most, files, &|name: &str| disc.open(name), with)
}

/// The same of a disc whose maps are read only where a sky needs them.
pub fn with_files<R: Read + Seek, T>(
    most: usize,
    files: &Files,
    disc: &dyn Fn(&str) -> std::result::Result<R, String>,
    with: impl FnOnce(&mut dyn skybox::Sources) -> T,
) -> T {
    let mut shared: Vec<SharedFiles<R>> = (0..most).map(|_| SharedFiles::default()).collect();
    let mut maps = Opens { disc, free: shared.iter_mut().collect() };
    let mut held = Held::new(files, move |name: &str| {
        let source = maps.open(name).map_err(|why| skybox::Error(format!("{name}: {why}")))?;
        Ok(Box::new(source) as Box<dyn TagSource + '_>)
    });
    with(&mut held)
}

struct Opens<'a, R> {
    disc: &'a dyn Fn(&str) -> std::result::Result<R, String>,
    free: Vec<&'a mut SharedFiles<R>>,
}

impl<'a, R: Read + Seek> Opens<'a, R> {
    fn open(&mut self, name: &str) -> std::result::Result<MapSource<'a, R>, String> {
        let opened = |file: R| Map::from_reader(file).map_err(|e| e.to_string());
        // One that is not there takes no place.
        let map = opened((self.disc)(name)?)?;
        let into = self.free.pop().ok_or("too many maps are open at once")?;
        for (stem, file) in SHARED {
            // A disc without one says so when a piece needs it.
            if let Ok(shared) = (self.disc)(stem) {
                into.set_unread(file, opened(shared)?);
            }
        }
        MapSource::new(Schema::builtin(), map, into).map_err(|e| e.to_string())
    }
}

/// The document in `sources` ready for a build; `None` when there is none.
pub fn from_package(sources: &Path, eye: [f32; 3]) -> Result<Option<Dressed>> {
    let Some(sky) = read(sources)? else { return Ok(None) };
    let loaded = load(sources, &sky);
    let out = dress(&sky, &loaded, eye, ROWS)?;
    // Loaded with the pictures for the pieces alone.
    let files = if sky.pieces().next().is_some() { loaded.files } else { Arc::new(files(sources, &sky)) };
    Ok(Some(out.with_parts(&sky, files)))
}

/// Writes down in `sources` what the map was built with, or that it wore no
/// sky of its own.
pub(crate) fn keep(sources: &Path, worn: Option<&Worn>) -> std::io::Result<()> {
    let at = sources.join(WORN_FILE);
    match worn {
        Some(worn) => {
            let text = serde_json::to_vec_pretty(worn).map_err(std::io::Error::other)?;
            content::store::write_atomic(&at, &text)
        }
        None => crate::build::remove_if_there(&at),
    }
}

impl Dressed {
    /// It with what `sky`, the document it is, has besides a dome.
    pub(crate) fn with_parts(mut self, sky: &Sky, files: Arc<Files>) -> Dressed {
        let more = sky.pieces().next().is_some() || sky.has_clouds(self.worn.hour);
        self.parts = more.then(|| Arc::new((sky.clone(), files)));
        self.falls = workspace::weather_goes(sky).then(|| Arc::new(sky.clone()));
        self
    }

    /// The sky with its pieces cut from `disc` and its clouds a part of their
    /// own, ready to go into a map as the folder `folder` of tags.
    pub(crate) fn cut(
        &mut self,
        folder: &str,
        disc: &impl Disc,
    ) -> Result<()> {
        if let Some(sky) = &self.falls {
            match weather(sky, disc) {
                Ok(tags) => self.weather = tags.map(Arc::new),
                Err(why) => self.notes.push(format!("nothing falls from it in Retail: {why}")),
            }
        }
        let Some(of) = self.parts.take() else { return Ok(()) };
        timing::starts(progress::SKY);
        let (sky, files) = &*of;
        let hour = self.worn.hour;
        let painted = if sky.has_clouds(hour) {
            files.painted(sky, hour, ROWS).map_err(|e| Error::Sky(e.to_string()))?
        } else {
            sky.is_painted(hour).then(|| {
                let Image { width, height, pixels } = Image::clone(&self.dome.picture);
                skybox::Picture { width, height, rgba: pixels }.into()
            })
        };
        let made = with_files(maps_of(sky), files, &|name: &str| disc.open(name), |sources| {
            skybox::build::prepare(sky, hour, painted, folder, &mut Cutter::default(), sources)
        });
        let made = made.map_err(|e| Error::Sky(e.to_string()))?;
        self.notes.extend(made.notes.iter().cloned());
        self.clouds = sky.depth_source(hour, &made.clouds);
        // With every piece left out it is the dome that any other is.
        self.dome.sky = (!made.is_empty()).then(|| Arc::new(made));
        Ok(())
    }

    /// The sky's light in place of the template's; its greys stay.
    pub(crate) fn light(&self, lights: &mut Lights) {
        let Lamp { azimuth, up, colour, power, fill } = self.worn.lamp;
        lights.sun = Sun { azimuth, elevation: up, color: colour, power };
        lights.fill = fill;
    }
}

#[cfg(test)]
#[path = "sky_tests.rs"]
mod tests;
