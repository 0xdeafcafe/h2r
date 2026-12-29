//! The whole levels that can be dragged into a map
//! (docs/apps/studio/whole-levels.md): each structure BSP of the disc's and of
//! those brought from another game, read on a worker as they are asked for.
//!
//! An imported level is opened as the game opens it
//! ([`super::store_levels`]), and read as one of the disc's is. Only its
//! shaders are its own game's, which [`Halo3Paint`] reads.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use editor_core::MapSource;
use h1_store::LevelEntry;
use h1_store::key::Game as StoreGame;
use h3_tags::shader::{Halo3Shader, Map};
use level_read::elsewhere::{Brought, Elsewhere, Paint, Painted, Sources, Stood, part_name};
use level_read::pack::{self, Watch};
use level_read::wholes;
use level_sources::Mode;
use structure_pack::recipe::{LevelRow, Recipe};
use structure_pack::{Packed, Style, whole};
use timeline::host_clock::Instant;

use super::App;
use super::level_catalog::What;
use super::map_pack::Picture;
use super::store_levels::StoreLevels;

const NO_DISC: &str = "Open your Halo 2 disc first: levels are read with its shared maps";
/// How often a new import is looked for.
const LOOK: Duration = Duration::from_secs(2);

/// One structure BSP of a level, as the Library lists it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WholeLevel {
    pub recipe: Recipe,
    /// What a person calls the level it is of.
    pub level: String,
    /// The game it was brought from; none for one of the disc's.
    pub game: Option<StoreGame>,
}

/// What the Library shows of a level beside its name.
#[derive(Clone, Debug, Default)]
pub(crate) struct LevelCard {
    /// The level, as [`Recipe::level`] has it.
    pub level: String,
    pub title: String,
    pub game: Option<StoreGame>,
    pub campaign: bool,
    pub picture: Option<Arc<Picture>>,
    /// What it is converted from and its name there, while it is not.
    pub convert: Option<(String, String)>,
}

enum Listed {
    Level(Vec<WholeLevel>),
    /// A level that did not open, and why.
    Not(String),
}

/// What the list was read from: another one is another list.
#[derive(Clone, Debug, Default, PartialEq)]
struct Of {
    discs: Vec<PathBuf>,
    brought: Vec<(StoreGame, LevelRow)>,
}

#[derive(Default)]
pub(crate) struct WholeLevels {
    of: Of,
    looked: Option<Instant>,
    coming: Option<mpsc::Receiver<Listed>>,
    pub rows: Vec<WholeLevel>,
    /// Levels that are not in `rows`, and why.
    pub notes: Vec<String>,
}

impl WholeLevels {
    /// Whether more of them are still to come.
    pub(crate) fn is_reading(&self) -> bool {
        self.coming.is_some()
    }

    fn take(&mut self, listed: Listed) {
        match listed {
            Listed::Level(rows) => self.rows.extend(rows),
            Listed::Not(why) => self.notes.push(why),
        }
    }

    /// Takes what is in, or all there will be when somebody `waits`.
    fn follow(&mut self, waits: bool) {
        while let Some(coming) = &self.coming {
            let next = match waits {
                true => coming.recv().map_err(|_| mpsc::TryRecvError::Disconnected),
                false => coming.try_recv(),
            };
            match next {
                Ok(listed) => self.take(listed),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => self.coming = None,
            }
        }
    }

    fn get(&self, key: &str) -> Option<&Recipe> {
        self.rows.iter().map(|row| &row.recipe).find(|r| r.key == key)
    }
}

/// The levels brought from another game, read out of the store.
struct Imported {
    data: PathBuf,
    levels: Arc<dyn StoreLevels>,
    rows: Vec<(StoreGame, LevelRow)>,
    /// Where the shared maps are that they are built on.
    shared: Option<(PathBuf, Option<(u64, u64)>)>,
}

impl Imported {
    fn find(&self, level: &str) -> anyhow::Result<(StoreGame, &str)> {
        let row = self.rows.iter().find(|(_, row)| row.name == level);
        let (game, row) = row.ok_or_else(|| anyhow::anyhow!("{level} is not imported"))?;
        let stem = row.name.strip_prefix(&game.map_name("")).unwrap_or(&row.name);
        Ok((*game, stem))
    }
}

impl Elsewhere for Imported {
    fn levels(&self) -> Vec<LevelRow> {
        self.rows.iter().map(|(_, row)| row.clone()).collect()
    }

    fn open(&self, level: &str) -> anyhow::Result<Brought> {
        let (game, stem) = self.find(level)?;
        let (path, region) = self.shared.clone().ok_or_else(|| anyhow::anyhow!(NO_DISC))?;
        let file = self.levels.store_file(&self.data, game, stem).map_err(|why| anyhow::anyhow!(why))?;
        let source = scenario_edit::MapSource::region(path, region).with_store(file);
        let paint = (game == StoreGame::Halo3).then(|| Box::new(Halo3Paint { data: self.data.clone() }) as Box<dyn Paint>);
        Ok(Brought { source, paint })
    }

    fn parts(&self, level: &str) -> anyhow::Result<Vec<String>> {
        let (game, stem) = self.find(level)?;
        // Opening one builds its whole map, so its parts are read from the
        // store: a multiplayer level is one, a mission's scenario names them.
        if is_multiplayer(&entry(&self.data, game, stem)) {
            return Ok(vec![stem.replace('_', " ")]);
        }
        let root = content::store::tags_root(&self.data);
        let level = LevelEntry::read_in(game, &root, stem)?.ok_or_else(|| anyhow::anyhow!("{level} is not imported"))?;
        let named = level.structures(&root)?;
        Ok(named.iter().enumerate().map(|(i, bsp)| part_name(i, bsp.as_ref().map(|key| key.path.as_str()))).collect())
    }
}

/// The file that says a level is in the store.
fn entry(data: &Path, game: StoreGame, stem: &str) -> PathBuf {
    folder(data, game).join(format!("{stem}.toml"))
}

fn folder(data: &Path, game: StoreGame) -> PathBuf {
    content::store::tags_root(data).join(game.dir()).join("levels")
}

fn is_multiplayer(entry: &Path) -> bool {
    let text = std::fs::read_to_string(entry).unwrap_or_default();
    text.lines().take_while(|line| !line.starts_with('[')).any(|line| line.trim() == "kind = \"multiplayer\"")
}

/// Reads what a Halo 3 shader is drawn with: its first layer's base map, out
/// of the pack of textures the level's structure came with.
struct Halo3Paint {
    data: PathBuf,
}

impl Paint for Halo3Paint {
    fn paint(&mut self, shader: &[u8], on: Stood) -> Option<Painted> {
        let shader = Halo3Shader::parse(shader)?;
        let layer = shader.layers.iter().find(|l| l.drawn);
        let key = layer.and_then(|l| l.maps[Map::Base as usize]);
        Some(Painted {
            picture: key.and_then(|key| self.picture(key, on)),
            cut_out: shader.alpha_test.is_some(),
        })
    }
}

impl Halo3Paint {
    fn picture(&self, key: u64, on: Stood) -> Option<structure_import::Picture> {
        let bsp = u16::try_from(on.bsp).ok()?;
        let keys = [key].into();
        let (_, pack) = level_packs::imported_structure::textures(&self.data, bsp, on.checksum, Some(&keys), |_, _| {})?;
        let texture = pack.textures.iter().find(|t| t.key == key)?;
        Some(structure_import::Picture {
            name: format!("{key:016x}"),
            width: texture.width,
            height: texture.height,
            rgba: texture.rgba_level(0)?,
        })
    }
}

/// Every level that can be read here, for a worker.
#[derive(Clone)]
pub(crate) struct LevelsHere {
    discs: Vec<PathBuf>,
    disc: Arc<OnceLock<Option<MapSource>>>,
    data: PathBuf,
    levels: Arc<dyn StoreLevels>,
    brought: Vec<(StoreGame, LevelRow)>,
}

impl LevelsHere {
    /// Does `work` with them.
    fn with<T>(&self, work: impl FnOnce(Sources<'_>) -> anyhow::Result<T>) -> Result<T, String> {
        let disc = self.disc.get_or_init(|| super::palettes::whole_of(&self.discs));
        let disc = disc.as_ref().ok_or(NO_DISC)?;
        let brought = self.imported(disc);
        work(Sources { disc, elsewhere: Some(&brought) }).map_err(|e| format!("{e:#}"))
    }

    fn imported(&self, disc: &MapSource) -> Imported {
        Imported {
            data: self.data.clone(),
            levels: self.levels.clone(),
            rows: self.brought.clone(),
            shared: disc.location("shared").ok(),
        }
    }

    /// The imported ones, for what cuts from the open `disc`.
    pub(crate) fn elsewhere(&self, disc: &MapSource) -> Arc<dyn Elsewhere> {
        Arc::new(self.imported(disc))
    }

    /// All of a whole level but its pictures.
    pub(crate) fn read(&self, recipe: &Recipe) -> Result<Packed, String> {
        self.with(|sources| wholes::read(sources, recipe))
    }

    /// Cuts whole levels into the player's pack, for a build.
    pub(crate) fn cut(&self, recipes: &[Recipe]) -> Result<(), String> {
        let watch = Watch { stop: &|| false, say: &|_| {} };
        self.with(|sources| pack::add_from(sources, &self.data, recipes, None, watch)).map(drop)
    }

    /// Gives `say` one level after another.
    fn list(&self, say: &dyn Fn(Listed) -> bool) -> Result<(), String> {
        self.with(|sources| {
            for row in sources.levels()? {
                let game = self.brought.iter().find(|(_, own)| own.name == row.name).map(|(game, _)| *game);
                let whole = |recipe| WholeLevel { recipe, level: row.title.clone(), game };
                let listed = match wholes::of(sources, &row) {
                    Ok(recipes) => Listed::Level(recipes.into_iter().map(whole).collect()),
                    Err(why) => Listed::Not(format!("{} is not listed: {why:#}", row.title)),
                };
                if !say(listed) {
                    break;
                }
            }
            Ok(())
        })
    }
}

impl App {
    /// The levels of other games that are imported.
    fn brought_levels(&self) -> Vec<(StoreGame, LevelRow)> {
        let data = self.data_root();
        let mut out = Vec::new();
        for game in StoreGame::all() {
            let files = std::fs::read_dir(folder(&data, game)).into_iter().flatten().flatten();
            let mut stems: Vec<String> = files
                .map(|f| f.path())
                .filter(|p| p.extension().is_some_and(|e| e == "toml"))
                .filter_map(|p| Some(p.file_stem()?.to_str()?.to_owned()))
                .collect();
            stems.sort();
            out.extend(stems.into_iter().map(|stem| {
                let row = LevelRow {
                    name: game.map_name(&stem),
                    title: self.name_in_store(game, &stem),
                    // The importer does not say who built a level.
                    style: Style::Forerunner,
                    ground: Vec::new(),
                    built: Vec::new(),
                    rock: Vec::new(),
                };
                (game, row)
            }));
        }
        out
    }

    /// Every level there is to read, for a worker to take along.
    pub(crate) fn levels_here(&self) -> LevelsHere {
        LevelsHere {
            discs: self.disc_places(),
            disc: Arc::default(),
            data: self.data_root(),
            levels: self.store_levels(),
            brought: self.brought_levels(),
        }
    }

    /// The whole levels as far as they are listed. The first call starts the
    /// list, and so does one after a disc was opened or a game imported.
    pub(crate) fn whole_levels(&mut self) -> &WholeLevels {
        self.whole_levels.follow(false);
        if self.whole_levels.looked.is_some_and(|at| at.elapsed() < LOOK) {
            return &self.whole_levels;
        }
        let here = self.levels_here();
        let of = Of { discs: here.discs.clone(), brought: here.brought.clone() };
        let first = self.whole_levels.looked.replace(Instant::now()).is_none();
        if !first && self.whole_levels.of == of {
            return &self.whole_levels;
        }
        let (tx, coming) = mpsc::channel();
        std::thread::spawn(move || {
            let say = |listed| {
                let heard = tx.send(listed).is_ok();
                super::new_map::wake();
                heard
            };
            if let Err(why) = here.list(&say) {
                say(Listed::Not(why));
            }
        });
        self.whole_levels = WholeLevels {
            of,
            looked: self.whole_levels.looked,
            coming: Some(coming),
            ..WholeLevels::default()
        };
        &self.whole_levels
    }

    /// Every level the disc folder has of a game whose levels can stand in a
    /// map, once.
    pub(crate) fn level_cards(&self) -> Vec<LevelCard> {
        let mut out: BTreeMap<String, LevelCard> = BTreeMap::new();
        for tab in self.level_catalog("").tabs {
            let game = StoreGame::from_dir(&tab.key);
            if game.is_none() && tab.key != "halo2" {
                continue;
            }
            for e in tab.groups.into_iter().flat_map(|g| g.entries) {
                let convert = match &e.what {
                    What::Open(_) => None,
                    What::ImportOpen { id, .. } => Some((id.clone(), e.stem.clone())),
                    _ => continue,
                };
                let level = game.map_or_else(|| e.stem.clone(), |game| game.map_name(&e.stem)).to_ascii_lowercase();
                let card = out.entry(level.clone()).or_insert_with(|| LevelCard {
                    level,
                    title: e.title.clone(),
                    game,
                    campaign: e.mode == Mode::Campaign,
                    picture: None,
                    convert: convert.clone(),
                });
                card.picture = card.picture.take().or_else(|| e.picture.cloned());
                // One source of several is enough.
                card.convert = card.convert.take().filter(|_| convert.is_some());
            }
        }
        out.into_values().collect()
    }

    /// Converts level `stem` of `source` alone. It is listed once that is
    /// done.
    pub(crate) fn convert_level(&mut self, source: &str, stem: &str) -> Result<(), String> {
        self.content_install_with(source, &super::games::What::levels([stem])).map(drop)
    }

    /// The recipe of whole level `key`, when it is one. A call that `waits`
    /// lets the list come in first.
    pub(crate) fn whole_level(&mut self, key: &str, waits: bool) -> Result<Option<Recipe>, String> {
        if !key.starts_with(whole::KEY) {
            return Ok(None);
        }
        // Only those with their ground are listed.
        let full = &whole::key_with(key, true);
        self.whole_levels();
        if waits && self.whole_levels.get(full).is_none() {
            self.whole_levels.follow(true);
        }
        let levels = &self.whole_levels;
        if let Some(recipe) = levels.get(full) {
            return Ok(Some(if whole::is_bare(key) { whole::bare(recipe) } else { recipe.clone() }));
        }
        if levels.is_reading() {
            return Err("the levels are still being listed: ask again in a moment".into());
        }
        let why = levels.notes.first().map(|why| format!(" ({why})")).unwrap_or_default();
        Err(format!("there is no whole level {key} here{why}"))
    }
}

#[cfg(test)]
#[path = "whole_levels_tests.rs"]
mod tests;
