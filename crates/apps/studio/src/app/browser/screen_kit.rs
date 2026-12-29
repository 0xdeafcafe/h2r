//! The game's own code that draws its menus, in the browser
//! (docs/apps/studio-web/web-editor.md, "UI screens"): by the names of the
//! native build's (`app/screen_kit.rs`), without the rest of the game that
//! `boot` brings. The files its screens are described and drawn with come
//! with the page's module ([`bring`]). The disc's are read as they are needed.

use std::io::BufReader;
use std::path::PathBuf;
use std::sync::OnceLock;

use anyhow::{Context as _, anyhow};
use h2_web::on_demand::DiscBytes;
use h2_web::scenario::maps_path;

pub(crate) use game_core::ui_kit;

use super::App;
use super::art_reads::{Got, Place};
use super::disc_reads;
use ui_kit::data::docs::{self, UiDocs};
use ui_kit::preview::{Disc, Files, MapFile};

/// A file of the `ui` package: its path in the package, and its bytes.
pub type UiFile = (&'static str, &'static [u8]);

/// Where the pictures our screens add to the game's are among the page's
/// files. Not under `/data`: the module has them on every visit.
pub(super) const ART: &str = "/ui/art";

static FILES: OnceLock<&'static [UiFile]> = OnceLock::new();

/// The files of the `ui` package (`crates/apps/studio-web/build.rs`), before
/// the page starts.
pub fn bring(files: &'static [UiFile]) {
    let _ = FILES.set(files);
}

fn install() -> Result<(), String> {
    let files = *FILES.get().ok_or("the files our screens are described in did not come with the page")?;
    let owned = files.iter().map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec())).collect();
    docs::install(UiDocs::from_files(&owned)?)?;
    // The screens of the crates above the kit's, as boot registers them.
    game_theater::theater_ui::register_screens();
    game_forge::forge_screens::register_screens();
    // On another target `hostfs` is the computer's own disk.
    #[cfg(target_arch = "wasm32")]
    for (name, bytes) in files {
        let Some(picture) = name.strip_prefix("art/") else { continue };
        let path = PathBuf::from(ART).join(picture);
        let folder = path.parent().map_or(Ok(()), hostfs::create_dir_all);
        folder.and_then(|()| hostfs::write(&path, bytes)).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

/// Why the screens cannot be shown, if they cannot. The first call sets them
/// up: that is the page's start (`web::start`), since the window keeps the
/// Menus page's list of icons from the moment it is made.
pub(crate) fn off() -> Option<&'static str> {
    static DONE: OnceLock<Result<(), String>> = OnceLock::new();
    DONE.get_or_init(install).as_ref().err().map(String::as_str)
}

/// The files of the open map's disc, for the screens drawn from it.
#[derive(Clone)]
pub(crate) struct DiscFiles {
    bytes: DiscBytes,
    reads: disc_reads::Disc,
}

impl PartialEq for DiscFiles {
    fn eq(&self, other: &Self) -> bool {
        self.bytes.is(&other.bytes)
    }
}

impl DiscFiles {
    /// `None` while no map is open.
    pub(super) fn of(app: &App) -> Option<Self> {
        Some(Self { bytes: app.start.bytes.clone()?, reads: app.disc() })
    }

    /// The menu tags of `map` and what they draw with.
    pub(super) fn open(&self, map: &str) -> Got<Disc> {
        let disc = Disc::open_from(&mut OnPage(&self.bytes), map).map_err(|e| format!("{e:#}"))?;
        let bytes = self.bytes.clone();
        Ok(disc.with_lacks(move || bytes.lacks()))
    }

    /// What `job` makes of the disc, or [`super::art_reads::READING`] while
    /// its bytes are on their way.
    pub(super) fn read<T>(&self, what: Place, job: impl FnOnce() -> Got<T>) -> Got<T> {
        self.reads.read(what, job)
    }

    /// Whether the job that runs lacks bytes, so that nothing it made is
    /// kept.
    pub(super) fn lacks(&self) -> bool {
        self.bytes.lacks()
    }
}

struct OnPage<'a>(&'a DiscBytes);

impl OnPage<'_> {
    fn path(&self, name: &str) -> anyhow::Result<PathBuf> {
        self.0.named(name).map(maps_path).ok_or_else(|| anyhow!("{name} is not on the disc"))
    }
}

impl Files for OnPage<'_> {
    fn font(&mut self, name: &str) -> anyhow::Result<Vec<u8>> {
        let path = self.path(&format!("fonts/{name}"))?;
        hostfs::read(&path).with_context(|| path.display().to_string())
    }

    fn map(&mut self, name: &str) -> anyhow::Result<MapFile> {
        let path = self.path(&format!("{name}.map"))?;
        let file = hostfs::File::open(&path).with_context(|| path.display().to_string())?;
        let length = file.metadata()?.len();
        Ok(MapFile { reader: Box::new(BufReader::new(file)), base: 0, length })
    }
}
