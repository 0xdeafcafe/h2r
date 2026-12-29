//! What the page has to open (docs/apps/studio-web/web-editor.md, "The
//! window"): the disc and its maps, what is being read, and what the Home
//! page was asked to open. The shell fills it from the page's host and
//! turns what was asked into requests; Home draws it.

use h2_web::on_demand::DiscBytes;

use super::made::Own;
use super::others::{Game, Others, game_of};
use super::shell::DiscMap;
use crate::app::imports_titles::Group;
use crate::app::map_cards::{place, shared_map_name};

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

/// A map to open, by the name its level has in its game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub map: DiscMap,
    pub title: String,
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
    /// What the video of a short film has for the page's encoder.
    Film(FilmAsk),
    /// What Live is asked for, as the account the site has signed in.
    Live(LiveAsk),
    /// Open the site's sign-in in a tab of its own.
    SignIn,
    /// Give the visitor a file of this name.
    Download { name: String, bytes: Vec<u8> },
}

/// The page's encoder of videos, and the videos it wrote, which this tab has
/// until it closes (docs/apps/studio-web/web-editor.md, "A film's video").
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilmAsk {
    /// Begin one, as `ask` has it in JSON (`filmCodec.ts`), with the whole of
    /// its sound: left and right in turn, as little-endian `f32`.
    Start { ask: String, sound: Option<Vec<u8>> },
    /// Picture `n`, as RGBA, the top row first.
    Frame { n: u64, pixels: Vec<u8> },
    /// That was the last picture.
    End,
    /// Leave it: nothing of it is kept.
    Stop,
    /// Show the finished video of this name in a tab of its own.
    Play(String),
    /// Download it.
    Download(String),
}

/// What the encoder says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilmHeard {
    /// It takes pictures.
    Ready,
    /// The encoder has taken the picture of this number, from 0.
    Took(u64),
    /// The video is whole, and this tab has it.
    Done { name: String, bytes: u64 },
    Failed(String),
}

/// Something for Live, which the page signs (`web/src/halo2/studio/liveDesk.ts`,
/// `LiveAsk`). The key stays with the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveAsk {
    /// Its answer has the same number.
    pub turn: u32,
    /// What it is, as JSON.
    pub ask: String,
    /// The files that go with it, one after another.
    pub bytes: Vec<u8>,
}

/// What the page says of Live.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveHeard {
    /// The answer as JSON, with the bytes of a file when it is one.
    Answer { turn: u32, json: String, bytes: Vec<u8> },
    /// Live has this many files of a share.
    Sent { turn: u32, n: usize },
    Failed { turn: u32, why: String },
    /// Someone signed in to the site or out of it.
    Changed,
}

/// What the page says of the camera or the video of motion capture
/// (`web/src/halo2/studio/bodyCamera.ts`).
#[derive(Clone, Debug, PartialEq)]
pub enum BodyHeard {
    /// The cameras there are, as JSON: a list of `{id, name}`.
    Cameras(String),
    /// A video was picked or dropped, by its name.
    Picked(String),
    /// A picture for the session `turn`, and the person in it as
    /// `mocap::landmarks` has them.
    Seen { turn: u32, time: f64, picture: body_camera::Picture, person: Option<Vec<f32>> },
    Ended(u32),
    Failed { turn: u32, why: String },
}

impl BodyHeard {
    /// Tell it to what asked.
    pub fn tell(self) {
        use body_camera::page;
        match self {
            Self::Cameras(list) => {
                #[derive(serde::Deserialize)]
                struct Camera {
                    id: String,
                    name: String,
                }
                let list: Vec<Camera> = serde_json::from_str(&list).unwrap_or_default();
                page::cameras_are(list.into_iter().map(|c| body_camera::CameraInfo { id: c.id, name: c.name }).collect());
            }
            Self::Picked(name) => page::picked(name),
            Self::Seen { turn, time, picture, person } => page::seen(turn, time, picture, person.as_deref()),
            Self::Ended(turn) => page::ended(turn),
            Self::Failed { turn, why } => page::failed(turn, why),
        }
    }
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
    /// The main menu of the disc, whose lists name its levels. It is there with
    /// no level open, and is of the disc that is listed while a level of the
    /// one before is still open.
    pub menu: Option<DiscBytes>,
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

    /// Every map that opens, `named` by its file, in the order the computer
    /// has them: the campaign as it is played, the others by title, then the
    /// files that are no level. Each other game's levels follow the disc's.
    pub fn listed(&self, named: impl Fn(&str) -> String) -> Vec<Listed> {
        let mut all: Vec<Listed> = self.maps().map(|map| Listed { title: named(map.stem()), map: map.clone() }).collect();
        all.sort_by_cached_key(|l| {
            let (group, stem) = (l.map.group(), l.map.stem().to_ascii_lowercase());
            (game_of(&l.map.path).map(str::to_owned), group, place(group == Group::Campaign, &l.title, &stem))
        });
        all
    }

    /// [`Self::listed`] without the files that are no level, unless there is
    /// nothing else to open.
    pub fn levels(&self, named: impl Fn(&str) -> String) -> Vec<Listed> {
        let all = self.listed(named);
        if all.iter().all(|l| l.map.group() == Group::Other) {
            return all;
        }
        all.into_iter().filter(|l| l.map.group() != Group::Other).collect()
    }

    /// What was asked since the last time, in order.
    pub fn take(&mut self) -> Vec<Ask> {
        std::mem::take(&mut self.asks)
    }
}

impl DiscMap {
    /// The list it stands in: a campaign's, a match's, or that of the menus
    /// and the shared resources.
    fn group(&self) -> Group {
        if shared_map_name(self.stem()).is_some() {
            return Group::Other;
        }
        match self.kind.as_str() {
            "campaign" => Group::Campaign,
            "multiplayer" => Group::Multiplayer,
            _ => Group::Other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(path: &str, kind: &str) -> DiscMap {
        DiscMap { path: path.into(), name: String::new(), kind: kind.into(), scenario: String::new(), bytes: 1 }
    }

    /// What an invented menu calls the maps of an invented disc.
    fn named(stem: &str) -> String {
        match stem {
            "02_second" => "Alpha",
            "01_first" => "Zulu",
            "a_field" => "Tango",
            "z_field" => "bravo",
            other => shared_map_name(other).unwrap_or(other),
        }
        .to_owned()
    }

    fn start(maps: Vec<DiscMap>) -> Start {
        Start { disc: Some(Disc { maps, ..Disc::default() }), ..Start::default() }
    }

    #[test]
    fn levels_are_listed_by_name_in_the_order_the_computer_has_them() {
        let mut start = start(vec![
            map("/maps/a_field.map", "multiplayer"),
            map("/maps/MainMenu.map", "main_menu"),
            map("/maps/02_second.map", "campaign"),
            map("/maps/z_field.map", "multiplayer"),
            map("/maps/01_first.map", "campaign"),
            map("/maps/shared.map", "multiplayer"),
        ]);
        let told = r#"{"games":[],"rows":[{"game":"halo1","stem":"a10","map":"halo1_a10","kind":"campaign","name":"","opens":true,"errors":0,"why":"","rev":"1"}],"job":null,"said":"","failed":false}"#;
        start.others.take(serde_json::from_str(told).unwrap());
        let titles = |list: Vec<Listed>| list.into_iter().map(|l| l.title).collect::<Vec<_>>();
        assert_eq!(titles(start.listed(named)), ["Zulu", "Alpha", "bravo", "Tango", "Main menu", "Shared", "halo1_a10"]);
        assert_eq!(titles(start.levels(named)), ["Zulu", "Alpha", "bravo", "Tango", "halo1_a10"]);
    }

    #[test]
    fn a_shared_map_opened_alone_is_still_listed() {
        let start = start(vec![map("shared.map", "shared")]);
        assert_eq!(start.levels(named).len(), 1);
    }
}
