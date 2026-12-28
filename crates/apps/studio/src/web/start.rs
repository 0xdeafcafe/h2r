//! What the page has to open (docs/apps/studio-web/web-editor.md, "The
//! window"): the disc and its maps, what is being read, and what the Home
//! page was asked to open. The shell fills it from the page's host and
//! turns what was asked into requests; Home draws it.

use h2_web::on_demand::DiscBytes;

use super::made::Own;
use super::others::{Game, Others};
use super::shell::DiscMap;

/// The open disc image or game folder.
#[derive(Clone, Debug, Default)]
pub struct Disc {
    pub name: String,
    pub maps: Vec<DiscMap>,
    /// The size of its `default.xbe`, 0 with none.
    pub executable: u64,
    /// Its fonts as they are called beside the maps (`fonts/<name>`), and
    /// their sizes.
    pub fonts: Vec<(String, u64)>,
}

/// What a page asked for, Home's the most of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// The picker for a disc image.
    Disc,
    /// The picker for a game folder.
    Folder,
    /// The picker for loose `.map` files.
    Files,
    /// The disc or folder the site remembers.
    Last,
    DiscStorage(&'static str),
    DiscIso(String),
    /// Stop the disc or level read in progress.
    StopRead,
    /// The map at this [`DiscMap::path`].
    Map(String),
    /// The open map again as the disc has it, without the geometry that was
    /// saved of it.
    Bare,
    /// The picker for a picture.
    Picture,
    /// The picker for a game type script.
    Script,
    /// The picker for a WAV or a FLAC.
    Sound,
    /// The picker for the file of a clip (`.glb`, `.gltf`, `.jma`).
    Clip,
    /// The picker for the file of a model (`.glb`, `.gltf`, `.obj`).
    Mesh,
    /// The picker for a file of text that ends so: a level's scripts
    /// (`.hsc`), a script listing (`.txt`), a game variant (`.h2variant`).
    Text(&'static str),
    /// The picker for the archive of a package (`.h2pkg`).
    Package,
    /// A copy of the open map with its edits in it, as File > Save patched
    /// copy makes.
    Copy,
    /// The patch from the open map to itself with a level's geometry
    /// `changes` in it. `text` is its description.
    Patch { text: String, changes: Vec<u8> },
    /// The SHA-256 of the whole of the open map as the disc has it.
    Sum,
    /// The buildings of this level of the disc, kept from before or cut now.
    Cut(String),
    /// End the cut that runs.
    StopCut,
    /// The ready-made structures of this level of the disc, kept from before
    /// or cut now.
    Structures(String),
    /// Those of these levels that the browser kept.
    KeptStructures(Vec<String>),
    /// End the cut of structures that runs.
    StopStructures,
    /// The list of every map's tags: those this browser has when it has all,
    /// or with `read` the rest read too.
    Lists { read: bool },
    /// End that reading.
    StopLists,
    /// What every map of the disc can place: `kept` for what this browser has
    /// when it has all, `read` to read the maps it lacks, `again` every map.
    Palettes(&'static str),
    /// End that reading. The maps that are read stay kept.
    StopPalettes,
    /// Draw these of the disc's pictures: a list of `tag_pictures::ask::Ask`
    /// as JSON.
    Pictures(String),
    /// Look through the levels' values, as `app::disc::Asked` in JSON says.
    Values(String),
    /// End that search.
    StopValues,
    /// Build a map of the visitor's own out of the disc
    /// (`h2_web::made_maps::Ask`, as JSON), or the package `own` again. The
    /// ready-made structures of the levels `structures` go with it.
    Build { ask: String, own: Option<Own>, mesh: Option<(String, Vec<u8>)>, structures: Vec<String> },
    /// End that build.
    StopBuild,
    /// Build a package on levels of the disc (`h2_web::package_build::Ask`, as
    /// JSON), with the `files` of what the build applies.
    Pack { ask: String, files: Vec<(String, Vec<u8>)> },
    /// End that build.
    StopPack,
    /// Give the visitor this level as that build made it.
    PackedLevel(String),
    /// Make the open level for the original Xbox (`h2_web::xbox::Ask`, as
    /// JSON) out of the package `own` when it was made here, with the `files`
    /// of what else goes in.
    Xbox { ask: String, own: Option<Own>, files: Vec<(String, Vec<u8>)> },
    /// End that, and let go of the file that was made.
    StopXbox,
    /// Give the visitor the file that was made, under this name.
    SaveXbox(String),
    /// Let go of the map the browser keeps for the package of this name,
    /// which is gone. Those of these SHA-256s can be brought back, and stay.
    ForgetMade(String, Vec<String>),
    /// The picker for a disc of this game, or the one the site remembers.
    OtherDisc(Game),
    /// The picker for a folder with discs and loose maps of Halo in it.
    OtherFolder,
    /// Take the disc of this game off. What was converted from it stays.
    ForgetOther(Game),
    /// Convert these levels of its disc, by their files' names.
    Convert { game: Game, levels: Vec<String> },
    /// End the conversion that runs. The levels that are done stay.
    StopConvert,
    /// Give the visitor a file of this name.
    Download { name: String, bytes: Vec<u8> },
}

/// A map's saved geometry, which is laid over the disc's map as it opens:
/// the patch, and the SHA-256 of the map it was made for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lay {
    pub sha256: String,
    pub patch: Vec<u8>,
}

#[derive(Debug, Default, serde::Deserialize)]
pub struct DiscStorage {
    pub keep: String,
    pub remove: String,
    pub progress: Option<u32>,
    pub message: String,
    pub place: String,
    pub handles: bool,
    pub keep_note: String,
    pub copy_name: String,

    pub load: String,
    pub note: String,
    pub isos: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Start {
    pub disc: Option<Disc>,
    /// The other games' discs and the levels that are converted from them.
    pub others: Others,
    /// How many were opened, so what is kept of one is not another's.
    pub discs: u32,
    /// The disc or folder the site remembers.
    pub remembered: Option<String>,
    pub disc_storage: DiscStorage,
    /// What is being read or written: its name.
    pub reading: Option<String>,
    pub can_cancel_read: bool,
    /// The open map's file name.
    pub file: Option<String>,
    /// The open document's outgoing references, read by the disc worker.
    pub links: Option<h2_web::tag_lists::MapTags>,
    /// The package of the open map when it was made here ([`super::made`]).
    pub made: Option<String>,
    /// It opened with the geometry that was saved of it ([`Lay`]).
    pub laid: bool,
    /// Its files, for what is read of them when a screen needs it.
    pub bytes: Option<DiscBytes>,
    asks: Vec<Ask>,
}

impl Start {
    pub fn ask(&mut self, ask: Ask) {
        self.asks.push(ask);
    }

    pub(crate) fn cancel_read(&mut self) {
        if std::mem::take(&mut self.can_cancel_read) {
            self.ask(Ask::StopRead);
        }
    }

    /// The maps that open: the disc's, then the converted levels.
    pub fn maps(&self) -> impl Iterator<Item = &DiscMap> {
        self.disc.iter().flat_map(|disc| &disc.maps).chain(self.others.maps())
    }

    /// What was asked since the last time, in order.
    pub fn take(&mut self) -> Vec<Ask> {
        std::mem::take(&mut self.asks)
    }
}
