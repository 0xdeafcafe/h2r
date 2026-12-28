//! The Scripts tool (docs/apps/studio/rich-editors.md, "Scripts"): the open
//! map's globals and scripts decompiled with the source's executable,
//! each name in the source a link, and the builtins' names. Compiling a
//! definition's source into the map is `app::script_edit`.
//!
//! The tables come from the map the scenario session has open
//! (`hs::Scenario::read`), the builtin and type tables from the source's
//! `default.xbe` (`editor_core::MapSource::executable`,
//! `hs::Catalog::from_xbe`), read when the map opens and never kept on
//! disk. The builtins this map does not call take their names from the
//! disc's other maps (`names`), from the tables `hs::identified` checks
//! against the executable, and from a script documentation listing the user
//! points at (`hs::Naming`). "Open in VS
//! Code" and "Open in Zed" write the scripts as a working copy
//! (`app::external`).
//!
//! The browser reads them from the disc the page has, once their bytes are
//! here ([`super::art_reads::READING`] until then). What needs a running
//! game or another program is the native build's, and
//! `app/browser/scripts.rs` has what the page does in its place.

#[cfg_attr(not(feature = "native"), path = "browser/script_names.rs")]
pub mod names;
pub mod nav;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hs::{Catalog, Expression, GlobalIndex, Item, ItemSource, Learnt, Literal, Naming, ScriptDoc};
use map::TagId;
use scenario_edit::BlockKind;
use scenario_edit::layout;

/// The tool's refusal without the executable.
pub const NO_EXECUTABLE: &str = "Scripts need the game's executable to name functions and types.";

/// What a link in the source names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LinkKind {
    Script,
    Global,
    /// A scenario object name: selects its placement.
    Object,
    /// A trigger volume, by name.
    Volume,
    /// A tag the scripts reference.
    Tag,
}

impl LinkKind {
    pub const ALL: [LinkKind; 5] = [
        LinkKind::Script,
        LinkKind::Global,
        LinkKind::Object,
        LinkKind::Volume,
        LinkKind::Tag,
    ];
    pub fn name(self) -> &'static str {
        match self {
            LinkKind::Script => "script",
            LinkKind::Global => "global",
            LinkKind::Object => "object",
            LinkKind::Volume => "volume",
            LinkKind::Tag => "tag",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == s)
    }
}

/// A name in a definition's source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// Byte offsets into the source.
    pub start: usize,
    pub end: usize,
    pub kind: LinkKind,
    /// The name it is matched by: the script or global's name, the object
    /// or volume name, the tag's name as the script spells it.
    pub name: String,
    /// The script or global's index, or the tag's id.
    raw: u32,
}

/// Where a link goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Item(Item),
    Placement(BlockKind, usize),
    Volume(usize),
    Tag(TagId),
}

/// One global or script.
#[derive(Clone, Debug)]
pub struct Entry {
    pub source: ItemSource,
    pub links: Vec<Link>,
    /// The script kind (`startup`, `static`, ...) or `global`.
    pub kind: String,
    /// The return type, or the global's type.
    pub type_name: String,
    /// The node slots the definition's source shows.
    pub nodes: usize,
    /// The recordings its source names (values of type
    /// `cutscene_recording`), once per mention.
    pub recordings: Vec<super::recordings::Key>,
}

/// The read tables.
#[derive(Clone, Debug)]
pub struct Loaded {
    pub map: String,
    /// Where the executable was read.
    pub executable: String,
    pub tables: hs::Scenario,
    pub catalog: Catalog,
    pub naming: Naming,
    /// What the disc's other maps call the builtins.
    pub learnt: Arc<Learnt>,
    /// The documentation listing, when one is set: as read, or why not.
    pub doc: Option<(PathBuf, Result<ScriptDoc, String>)>,
    /// Globals, then scripts, in table order.
    pub entries: Vec<Entry>,
}

/// The tool's state: the read tables, or why there are none.
#[derive(Default)]
pub struct ScriptsTool {
    /// The session revision read (`None`: no map open).
    pub(crate) for_rev: Option<Option<u64>>,
    pub state: Option<Result<Loaded, String>>,
    /// The map's recordings, read with the tables (`app::recordings`).
    pub recordings: Option<Result<Vec<super::recordings::Row>, String>>,
    /// The recordings as edited, with their undo stack.
    pub recording_doc: Option<super::recordings::Doc>,
    pub selected: Option<Item>,
    /// The definitions being edited in the Scripts tab. Held here rather
    /// than by the tab, so project history sees them while it is hidden.
    pub(crate) drafts: RefCell<nav::Drafts>,
    /// The script documentation listing to name builtins from.
    pub doc_path: Option<PathBuf>,
    /// The builtins' names from every map of the disc and the Map Pack.
    pub names: names::Names,
    pub(super) level_names: super::script_map_names::Cache,
    /// The working copy an outside editor has (`app::external`).
    #[cfg(feature = "native")]
    pub external: Option<super::external::WorkingCopy>,
    /// The tables as the map holds them and the undo stack of compiles
    /// (`app::script_edit`); none when the scripts did not read.
    pub edit: Option<super::script_edit::Doc>,
    /// How the last compile ended, for the tab.
    pub compile: Option<super::script_edit::Outcome>,
    /// Compiles and undos run, so the tab can tell its own has finished.
    pub compiles: u64,
    /// What goes into the running level while it is written.
    #[cfg(feature = "native")]
    pub swap: super::script_swap::Swap,
    /// The names and calls whose values the Running pane lists.
    pub watch: Vec<String>,
    /// The stops in the scripts, and the steps past them.
    #[cfg(feature = "native")]
    pub debug: super::script_debug::Debug,
    /// What the running game last said of its scripts.
    pub(crate) live: super::script_live::Live,
    /// The last expression sent to the paired game (`hs.eval`) and what
    /// it answered, as one line, or why it did not.
    #[cfg(feature = "native")]
    pub evaluated: Option<(String, Result<String, String>)>,
    /// The definition that was shown, while the scripts are read again.
    shown: Option<nav::Key>,
}

/// A Scripts tool command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScriptAction {
    /// Show a global or a script.
    Select(Item),
    /// Show a range of the definition as it stands in the level.
    SelectRange { item: Item, first: usize, last: usize },
    /// Follow link `link` of a definition's source.
    Follow { item: Item, link: usize },
    /// Open a definition supplied by the live level's name index.
    OpenName(script_names::Target),
    /// Name builtins from this listing too, or (`None`) without one.
    SetDoc(Option<PathBuf>),
    /// Read the names of the builtins off the disc's maps, after that failed.
    LearnNames,
    /// Write the working copy and open it in `code`, `zed` or (`None`)
    /// any editor, at the shown definition.
    #[cfg(feature = "native")]
    OpenInEditor(Option<&'static str>),
    /// Every script and global as a file the visitor's own editor opens.
    #[cfg(not(feature = "native"))]
    Download,
    /// Ask the page for such a file, to compile what was changed in it.
    #[cfg(not(feature = "native"))]
    BringBack,
    /// Ask the page for a script listing to name builtins from.
    #[cfg(not(feature = "native"))]
    PickDoc,
    /// Compile `source` into the map's tables (one undo step), or (not
    /// `apply`) only check it.
    Compile { source: String, apply: bool },
    /// Compile the new definition `source` into the map and show it.
    Add { source: String },
    /// Read the open map's scripts again, after they did not read.
    Reread,
    /// Compile the current draft and reload this scenario in the Studio test.
    #[cfg(feature = "native")]
    ApplyToTest { source: String },
    #[cfg(feature = "native")]
    ApplyWorkingToTest,
    /// Put `source` in the running level without loading it (`hs.swap`).
    #[cfg(feature = "native")]
    PutInGame { source: String },
    /// Compile the definitions the working copy changed or added.
    #[cfg(feature = "native")]
    CompileWorking,
    /// Undo (or redo) the last compile.
    CompileUndo { redo: bool },
    /// Play the recording `name` on `player`'s unit in the paired game
    /// and keep the path it takes (`recording.play`).
    #[cfg(feature = "native")]
    PlayRecording { name: String, player: u16 },
    /// Send the assistant `message` (the script editor's
    /// Ask AI).
    #[cfg(feature = "native")]
    AskAssistant { message: String },
    /// An Agent request's button: Send, Roll back, One undo step, End
    /// (`app::agent_edit`).
    #[cfg(feature = "native")]
    Agent(super::agent_edit::AgentAction),
    /// Evaluate an expression in the paired game (`hs.eval`); `ty` names
    /// the result's type where the expression's own is not fixed.
    #[cfg(feature = "native")]
    Eval { expression: String, ty: Option<String> },
}

impl ScriptsTool {
    /// Another level opens in the page, or none: what was typed stays, with
    /// the listing and the names of functions.
    #[cfg(not(feature = "native"))]
    pub(super) fn forget_level(&mut self) {
        let was = std::mem::take(self);
        (self.drafts, self.doc_path, self.compiles, self.names) = (was.drafts, was.doc_path, was.compiles, was.names);
    }
}

impl Loaded {
    /// Read the tables of `map` with the executable's bytes, or refuse.
    pub fn read<R: std::io::Read + std::io::Seek>(
        name: &str,
        map: &mut map::Map<R>,
        executable: Result<(String, Vec<u8>), String>,
        doc: Option<&Path>,
    ) -> Result<Self, String> {
        let (at, bytes) = executable.map_err(|e| format!("{NO_EXECUTABLE} {e}"))?;
        let xbe = xbe::Xbe::parse(&bytes)
            .map_err(|e| format!("{NO_EXECUTABLE} {at} is not an executable: {e}"))?;
        let mut catalog = Catalog::from_xbe(&xbe)
            .map_err(|e| format!("{NO_EXECUTABLE} {at} is not the supported one: {e}"))?
            .with_host_builtins();
        let tables =
            hs::Scenario::read(map).map_err(|e| format!("the scripts do not read: {e}"))?;
        catalog
            .observe(&tables)
            .map_err(|e| format!("the scripts do not check against {at}: {e}"))?;
        let each = tables
            .decompile_each(&catalog)
            .map_err(|e| format!("the scripts do not decompile: {e}"))?;
        let entries = each
            .into_iter()
            .map(|source| entry(&tables, &catalog, source))
            .collect::<Result<_, String>>()?;
        let mut loaded = Self {
            map: name.to_owned(),
            executable: at,
            naming: Naming::new(&catalog, None),
            learnt: Arc::default(),
            catalog,
            tables,
            doc: None,
            entries,
        };
        loaded.set_doc(doc);
        Ok(loaded)
    }

    /// Name the builtins again, with what the other maps call them.
    pub fn learn(&mut self, learnt: Arc<Learnt>) {
        self.learnt = learnt;
        self.name_again();
    }

    /// Name the builtins again, from this listing or without one.
    pub fn set_doc(&mut self, path: Option<&Path>) {
        self.doc = path.map(|p| (p.to_owned(), read_doc(p)));
        self.name_again();
    }

    pub(super) fn name_again(&mut self) {
        let doc = self.doc.as_ref().and_then(|(_, d)| d.as_ref().ok());
        self.naming = Naming::of(&self.catalog, &self.learnt, doc);
    }

    pub fn entry(&self, item: Item) -> Option<&Entry> {
        self.entries.iter().find(|e| e.source.item == item)
    }

    /// A script, else a global, by name.
    pub fn find(&self, name: &str) -> Option<Item> {
        let by = |want: fn(Item) -> bool| {
            self.entries
                .iter()
                .find(|e| want(e.source.item) && e.source.name == name)
                .map(|e| e.source.item)
        };
        by(|i| matches!(i, Item::Script(_))).or_else(|| by(|i| matches!(i, Item::Global(_))))
    }

    /// Definitions whose name or source contains `filter` (any case).
    pub fn matching(&self, filter: &str) -> impl Iterator<Item = &Entry> {
        let want = filter.to_lowercase();
        self.entries.iter().filter(move |e| {
            want.is_empty()
                || e.source.name.to_lowercase().contains(&want)
                || e.source.source.to_lowercase().contains(&want)
        })
    }

    /// Node slots no definition uses.
    pub fn free_nodes(&self) -> usize {
        self.tables.nodes().iter().filter(|n| !n.live()).count()
    }

    /// Where `link` goes in the scenario as it is now, or why nowhere.
    pub fn resolve(
        &self,
        link: &Link,
        scenario: Option<&scenario_edit::Scenario>,
    ) -> Result<Target, String> {
        match link.kind {
            LinkKind::Script => Ok(Target::Item(Item::Script(link.raw as usize))),
            LinkKind::Global => Ok(Target::Item(Item::Global(link.raw as usize))),
            LinkKind::Tag => Ok(Target::Tag(TagId(link.raw))),
            LinkKind::Object => {
                let s = scenario.ok_or("no scenario is open")?;
                object(s, &link.name)
            }
            LinkKind::Volume => {
                let s = scenario.ok_or("no scenario is open")?;
                let mut found = s
                    .volumes
                    .triggers
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| v.name.as_deref() == Some(link.name.as_str()));
                match (found.next(), found.next()) {
                    (Some((i, _)), None) => Ok(Target::Volume(i)),
                    (None, _) => Err(format!("no trigger volume is named {:?}", link.name)),
                    (Some(_), Some(_)) => Err(format!(
                        "more than one trigger volume is named {:?}",
                        link.name
                    )),
                }
            }
        }
    }

    /// The definitions that name recording `index` of `rows` (by its name
    /// or its number), with how many times.
    pub fn recording_uses(
        &self,
        rows: &[super::recordings::Row],
        index: usize,
    ) -> Vec<(Item, &str, usize)> {
        let Some(row) = rows.get(index) else {
            return Vec::new();
        };
        self.entries
            .iter()
            .filter_map(|e| {
                let n = e.recordings.iter().filter(|k| row.named_by(index, k)).count();
                (n > 0).then_some((e.source.item, e.source.name.as_str(), n))
            })
            .collect()
    }

    /// The definitions that name `name` as a `kind`, with how many times.
    pub fn uses(&self, kind: LinkKind, name: &str) -> Vec<(Item, &str, usize)> {
        self.entries
            .iter()
            .filter_map(|e| {
                let n = e
                    .links
                    .iter()
                    .filter(|l| l.kind == kind && (l.name == name || tag_id_matches(l, name)))
                    .count();
                (n > 0).then_some((e.source.item, e.source.name.as_str(), n))
            })
            .collect()
    }
}

fn tag_id_matches(link: &Link, name: &str) -> bool {
    link.kind == LinkKind::Tag && name == format!("{:#010x}", link.raw)
}

fn read_doc(path: &Path) -> Result<ScriptDoc, String> {
    let bytes = hostfs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    ScriptDoc::parse(&String::from_utf8_lossy(&bytes))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The placement object name `name` names, through the scenario's object
/// names block by its text.
fn object(s: &scenario_edit::Scenario, name: &str) -> Result<Target, String> {
    let mut found = (0..s.names.len()).filter(|&i| s.names.name(i) == Some(name));
    let i = match (found.next(), found.next()) {
        (Some(i), None) => i,
        (None, _) => return Err(format!("no object is named {name:?}")),
        (Some(_), Some(_)) => return Err(format!("more than one object is named {name:?}")),
    };
    let (ty, placement) = s
        .names
        .target(i)
        .ok_or_else(|| format!("object name {name:?} does not read"))?;
    let index = usize::try_from(placement)
        .map_err(|_| format!("object name {name:?} names no placement"))?;
    let kind = layout::BLOCKS
        .iter()
        .find(|b| b.object_type == Some(ty))
        .map(|b| b.kind)
        .ok_or_else(|| {
            format!("object name {name:?} names object type {ty}, which no placement block holds")
        })?;
    if index >= s.block(kind).len() {
        return Err(format!(
            "object name {name:?} names {} {index}, past the block's {}",
            s.block(kind).def.label,
            s.block(kind).len()
        ));
    }
    Ok(Target::Placement(kind, index))
}

pub(super) fn entry(tables: &hs::Scenario, catalog: &Catalog, source: ItemSource) -> Result<Entry, String> {
    let fail = |e: hs::Error| format!("{}: {e}", source.name);
    let (kind, type_name) = match source.item {
        Item::Global(i) => {
            let g = &tables.globals()[i];
            (
                "global".to_owned(),
                catalog.type_name(g.value_type()).map_err(fail)?.to_owned(),
            )
        }
        Item::Script(i) => {
            let s = &tables.scripts()[i];
            let kind = catalog
                .script_kinds()
                .get(s.kind() as usize)
                .cloned()
                .ok_or_else(|| format!("{}: unknown script kind {}", source.name, s.kind()))?;
            (
                kind,
                catalog.type_name(s.return_type()).map_err(fail)?.to_owned(),
            )
        }
    };
    let mut slots = std::collections::BTreeSet::new();
    let mut links = Vec::new();
    let mut recordings = Vec::new();
    for t in &source.tokens {
        slots.insert(t.datum);
        if t.head {
            slots.insert(hs::Datum(tables.node(t.datum).map_err(fail)?.data()));
        }
        if !t.head
            && let Some(k) = recording_key(tables, catalog, t.datum).map_err(fail)?
        {
            recordings.push(k);
        }
        if let Some((kind, name, raw)) = classify(tables, catalog, t.datum, t.head).map_err(fail)? {
            links.push(Link {
                start: t.start,
                end: t.end,
                kind,
                name,
                raw,
            });
        }
    }
    Ok(Entry {
        nodes: slots.len(),
        links,
        recordings,
        kind,
        type_name,
        source,
    })
}

/// The recording an atom of type `cutscene_recording` names.
fn recording_key(
    tables: &hs::Scenario,
    catalog: &Catalog,
    datum: hs::Datum,
) -> hs::Result<Option<super::recordings::Key>> {
    use super::recordings::Key;
    let Expression::Atom {
        source_type,
        literal,
        ..
    } = tables.expression(datum)?
    else {
        return Ok(None);
    };
    if catalog.type_name(source_type)? != "cutscene_recording" {
        return Ok(None);
    }
    Ok(match literal {
        Literal::Symbol { spelling, .. } => Some(Key::Name(spelling.to_owned())),
        Literal::Short(n) => Some(Key::Index(n.into())),
        Literal::Long(n) => Some(Key::Index(n.into())),
        _ => None,
    })
}

/// What a node names, if it names something the tool links to.
fn classify(
    tables: &hs::Scenario,
    catalog: &Catalog,
    datum: hs::Datum,
    head: bool,
) -> hs::Result<Option<(LinkKind, String, u32)>> {
    use hs::casts::types::{OBJECT_NAME, SCENERY_NAME};
    Ok(match tables.expression(datum)? {
        Expression::ScriptCall { index, script, .. } if head => Some((
            LinkKind::Script,
            script.name()?.to_owned(),
            u32::from(index),
        )),
        Expression::Global {
            index: GlobalIndex::Scenario(i),
            name,
            ..
        } => Some((LinkKind::Global, name.to_owned(), u32::from(i))),
        Expression::Atom {
            source_type,
            literal: Literal::Symbol { bits, spelling, .. },
            ..
        } => {
            if (OBJECT_NAME..=SCENERY_NAME).contains(&source_type) {
                Some((LinkKind::Object, spelling.to_owned(), 0))
            } else if catalog.type_name(source_type)? == "trigger_volume" {
                Some((LinkKind::Volume, spelling.to_owned(), 0))
            } else if tables.references().iter().any(|r| r.id().0 == bits) {
                Some((LinkKind::Tag, spelling.to_owned(), bits))
            } else {
                None
            }
        }
        _ => None,
    })
}

/// What the tool reads of a map.
struct LevelScripts {
    scripts: Result<Loaded, String>,
    /// The scenario payload's address and table header.
    header: Result<(u32, Vec<u8>), String>,
    recordings: Result<(Vec<super::recordings::Row>, super::recordings::Doc), String>,
}

impl super::App {
    /// Applying a script reloads the Studio-owned test of the current scenario.
    #[cfg(feature = "native")]
    pub fn can_apply_script_to_test(&self) -> Result<(), &'static str> {
        if self.pairing.held
            || !self.pairing.link.as_ref().is_some_and(|link| {
                link.paired && link.own.as_ref().is_some_and(|game| game.running)
            })
            || !matches!(self.game_at(), super::world::GameAt::Here)
        {
            return Err("Run this scenario in ick before applying a script to its test");
        }
        Ok(())
    }

    /// Read the open map's scripts when the session opened another map
    /// since (or none is open now).
    pub fn sync_scripts(&mut self) {
        let rev = self.session.is_open().then(|| self.session.world_rev());
        if self.scripts.for_rev == Some(rev) {
            return;
        }
        // The definition shown stays the one shown when the same map is
        // read again.
        let shown = self.scripts.selected.take().and_then(|i| match &self.scripts.state {
            Some(Ok(l)) => l.entry(i).map(|e| nav::Key::of(&l.map, e)),
            _ => None,
        });
        let shown = shown.or(self.scripts.shown.take());
        let read = match rev.map(|at| self.disc().read(("scripts", at), || Ok(self.read_level_scripts()))) {
            None => None,
            // Its bytes are on their way: it is asked again.
            Some(Err(why)) if super::art_reads::is_reading(&why) => {
                self.scripts.state = Some(Err(why));
                (self.scripts.edit, self.scripts.compile) = (None, None);
                (self.scripts.recordings, self.scripts.recording_doc) = (None, None);
                self.scripts.shown = shown;
                return;
            }
            Some(Err(why)) => Some(LevelScripts { scripts: Err(why.clone()), header: Err(why.clone()), recordings: Err(why) }),
            Some(Ok(read)) => Some(read),
        };
        self.scripts.for_rev = Some(rev);
        let (state, header, recordings) = match read {
            Some(read) => (Some(read.scripts), Some(read.header), Some(read.recordings)),
            None => (None, None, None),
        };
        self.scripts.state = state;
        self.scripts.edit = match &self.scripts.state {
            Some(Ok(l)) => header.and_then(Result::ok).map(|(base, header)| {
                super::script_edit::Doc::new(l.tables.clone(), base, header)
            }),
            _ => None,
        };
        self.show_level_scripts();
        if let (Some(k), Some(Ok(l))) = (shown, &self.scripts.state) {
            self.scripts.selected = l
                .entries
                .iter()
                .find(|e| nav::Key::of(&l.map, e) == k)
                .map(|e| e.source.item);
        }
        self.scripts_hold_names();
        self.scripts.compile = None;
        (self.scripts.recordings, self.scripts.recording_doc) = match recordings {
            None => (None, None),
            Some(Ok((rows, doc))) => (Some(Ok(rows)), Some(doc)),
            Some(Err(e)) => (Some(Err(e)), None),
        };
        match &self.scripts.state {
            Some(Err(e)) => {
                let e = format!("scripts: {e}");
                self.error(e);
            }
            Some(Ok(l)) if self.scripts.selected.is_none() => self.scripts.selected = l.entries.first().map(|e| e.source.item),
            _ => {}
        }
    }

    fn read_level_scripts(&self) -> LevelScripts {
        LevelScripts { scripts: self.read_scripts(), header: self.read_script_header(), recordings: self.read_recordings() }
    }

    fn read_scripts(&self) -> Result<Loaded, String> {
        let name = self.session.map_name().unwrap_or("map").to_owned();
        let source = self.session.source().ok_or("no scenario is open")?;
        let mut map = source.open().map_err(|e| e.to_string())?;
        #[cfg(feature = "native")]
        let executable = match self.source() {
            Some(s) => s.executable().map_err(|e| format!("{e:#}")),
            None => Err("no disc image or folder of maps is open".to_owned()),
        };
        #[cfg(not(feature = "native"))]
        let executable = self.game_file();
        let mut read = Loaded::read(
            &name,
            &mut map,
            executable,
            self.scripts.doc_path.as_deref(),
        )?;
        read.learn(self.scripts.names.learnt.clone());
        Ok(read)
    }

    /// The scenario payload's address and table header, from the source.
    fn read_script_header(&self) -> Result<(u32, Vec<u8>), String> {
        let source = self.session.source().ok_or("no scenario is open")?;
        let mut map = source.open().map_err(|e| e.to_string())?;
        hs::Scenario::read_header(&mut map).map_err(|e| e.to_string())
    }

    /// The read tables, or why there are none.
    pub fn scripts_loaded(&self) -> Result<&Loaded, String> {
        match &self.scripts.state {
            None => Err("open a scenario to see its scripts".to_owned()),
            Some(Err(e)) => Err(e.clone()),
            Some(Ok(l)) => Ok(l),
        }
    }

    /// The last compile was a save: it goes into the running level too.
    #[cfg(feature = "native")]
    fn saved_script_goes_in(&mut self, source: &str) {
        if matches!(&self.scripts.compile, Some(super::script_edit::Outcome::Done(report)) if report.applied) {
            self.script_saved(source);
        }
    }

    pub(crate) fn run_script(&mut self, action: ScriptAction) {
        self.sync_scripts();
        match action {
            ScriptAction::OpenName(target) => {
                if let Err(why) = self.open_script_target(target) {
                    self.error(why);
                }
            }
            ScriptAction::SetDoc(path) => {
                self.scripts.doc_path = path.clone();
                let Some(Ok(l)) = &mut self.scripts.state else {
                    return match path {
                        Some(p) => self.info(format!(
                            "script documentation: {} (read when the scripts read)",
                            p.display()
                        )),
                        None => self.info("script documentation: none"),
                    };
                };
                l.set_doc(path.as_deref());
                let line = match (&l.doc, &l.naming.report) {
                    (None, _) => Ok("builtins named without a listing".to_owned()),
                    (Some((_, Err(e))), _) => Err(e.clone()),
                    (Some((p, Ok(_))), Some(r)) => Ok(format!(
                        "{}: {} entries, {} builtins named by signature",
                        p.display(),
                        r.functions,
                        r.named
                    )),
                    (Some((p, Ok(_))), None) => Ok(p.display().to_string()),
                };
                match line {
                    Ok(m) => self.info(format!("script documentation: {m}")),
                    Err(e) => self.error(format!("script documentation: {e}")),
                }
            }
            #[cfg(feature = "native")]
            ScriptAction::AskAssistant { message } => {
                if let Err(why) = self.ask_assistant(message) {
                    self.error(why);
                }
            }
            #[cfg(feature = "native")]
            ScriptAction::Agent(action) => self.agent_action(action),
            ScriptAction::Compile { source, apply } => {
                self.run_script_compile(&source, apply);
                #[cfg(feature = "native")]
                self.saved_script_goes_in(&source);
            }
            ScriptAction::Add { source } => {
                self.run_script_compile(&source, true);
                if let Some(super::script_edit::Outcome::Done(r)) = &self.scripts.compile
                    && let Some((_, item)) = r.definitions.first()
                {
                    self.scripts.selected = Some(*item);
                }
            }
            ScriptAction::LearnNames => self.learn_script_names_again(),
            ScriptAction::Reread => {
                self.scripts.for_rev = None;
                self.sync_scripts();
            }
            #[cfg(feature = "native")]
            ScriptAction::ApplyToTest { source } => {
                if let Err(why) = self.can_apply_script_to_test() {
                    self.error(why);
                    return;
                }
                self.run_script_compile(&source, true);
                if matches!(&self.scripts.compile, Some(super::script_edit::Outcome::Done(report)) if report.applied) {
                    self.scripts.swap.level_loads();
                    self.pairing.requests.push(crate::play::pair::Request::Apply(crate::play::Apply::Reload));
                }
            }
            #[cfg(feature = "native")]
            ScriptAction::PutInGame { source } => {
                if let Err(why) = self.script_swap(&source) {
                    self.scripts.swap.went = super::script_swap::Went::Refused(why.line());
                }
            }
            #[cfg(feature = "native")]
            ScriptAction::ApplyWorkingToTest => {
                if let Err(why) = self.can_apply_script_to_test() {
                    self.error(why);
                    return;
                }
                self.check_working_copy(std::time::Instant::now(), true);
                let changed = self.scripts.external.as_ref()
                    .is_some_and(|copy| !copy.changes.changed.is_empty() || !copy.changes.added.is_empty());
                if changed {
                    match self.working_edits() {
                        Ok(source) => self.run_script(ScriptAction::ApplyToTest { source }),
                        Err(why) => self.error(format!("Scripts not applied: {why}")),
                    }
                } else {
                    self.pairing.requests.push(crate::play::pair::Request::Apply(crate::play::Apply::Reload));
                }
            }
            #[cfg(feature = "native")]
            ScriptAction::CompileWorking => {
                self.check_working_copy(std::time::Instant::now(), true);
                match self.working_edits() {
                    Ok(source) => {
                        self.run_script_compile(&source, true);
                        self.saved_script_goes_in(&source);
                    }
                    Err(why) => self.error(format!("script not compiled: {why}")),
                }
            }
            ScriptAction::CompileUndo { redo } => match self.script_step(redo) {
                Ok(true) => self.info(if redo { "compile redone" } else { "compile undone" }),
                Ok(false) => self.info("no compile to undo or redo"),
                Err(e) => self.error(format!("compile not undone: {}", e.line())),
            },
            #[cfg(feature = "native")]
            ScriptAction::PlayRecording { name, player } => {
                match crate::api::recordings::play_on(self, &name, player, None) {
                    Ok(_) => self.info(format!("recording {name}: playing on player {player}")),
                    Err(e) => self.error(format!("recording {name} not played: {}", e.message)),
                }
            }
            #[cfg(feature = "native")]
            ScriptAction::Eval { expression, ty } => {
                let answer = crate::api::scripts::eval_on(self, &expression, ty.as_deref());
                let line = match answer {
                    Ok(v) if v["ok"] == true => Ok(format!(
                        "{} {}",
                        v["type"].as_str().unwrap_or("?"),
                        if v["value"].is_null() { "void".to_owned() } else { v["value"].to_string() }
                    )),
                    Ok(v) => Err(v["error"].as_str().unwrap_or("not evaluated").to_owned()),
                    Err(e) => Err(e.message),
                };
                self.scripts.evaluated = Some((expression, line));
            }
            #[cfg(feature = "native")]
            ScriptAction::OpenInEditor(only) => {
                if let Err(why) = self.open_scripts_in_editor(None, only, true) {
                    self.error(format!("Scripts not opened: {why}"));
                }
            }
            #[cfg(not(feature = "native"))]
            ScriptAction::Download => self.scripts_download(),
            #[cfg(not(feature = "native"))]
            ScriptAction::BringBack => self.start.ask(crate::web::start::Ask::Text(super::script_files::SCRIPTS)),
            #[cfg(not(feature = "native"))]
            ScriptAction::PickDoc => self.start.ask(crate::web::start::Ask::Text(super::script_files::LISTING)),
            ScriptAction::Select(item) => match self.scripts_loaded() {
                Ok(l) if l.entry(item).is_some() => self.scripts.selected = Some(item),
                Ok(_) => self.error(format!("no {item:?} in the scripts")),
                Err(e) => self.error(e),
            },
            ScriptAction::SelectRange { item, first, last } => {
                let picked = self.scripts_loaded().is_ok_and(|l| {
                    let Some(entry) = l.entry(item) else { return false };
                    let source = &entry.source.source;
                    if first >= last || source.get(first..last).is_none() {
                        return false;
                    }
                    let mut drafts = self.scripts.drafts.borrow_mut();
                    let draft = drafts.entry(nav::Key::of(&l.map, entry)).or_insert_with(|| nav::Draft::new(source));
                    if draft.text != *source {
                        return false;
                    }
                    draft.select(first, last);
                    true
                });
                if picked {
                    self.scripts.selected = Some(item);
                }
            }
            ScriptAction::Follow { item, link } => {
                let target = self.scripts_loaded().and_then(|l| {
                    let e = l
                        .entry(item)
                        .ok_or_else(|| format!("no {item:?} in the scripts"))?;
                    let k = e.links.get(link).ok_or_else(|| {
                        format!(
                            "{} has {} links, not {}",
                            e.source.name,
                            e.links.len(),
                            link + 1
                        )
                    })?;
                    l.resolve(k, self.session.scenario())
                        .map(|t| (t, format!("{} {}", k.kind.name(), k.name)))
                        .map_err(|why| format!("{} {}: {why}", k.kind.name(), k.name))
                });
                match target {
                    Err(e) => self.error(e),
                    Ok((target, what)) => {
                        self.info(format!("followed {what}"));
                        self.follow(target);
                    }
                }
            }
        }
    }

    #[cfg(feature = "native")]
    fn follow(&mut self, target: Target) {
        use super::{Action, Selection, TagAction, ToolKind};
        match target {
            Target::Item(item) => self.scripts.selected = Some(item),
            Target::Placement(kind, index) => {
                self.run(Action::GoTo(Selection::Placement(kind, index)));
            }
            Target::Volume(index) => {
                self.run(Action::SelectVolume(Some(index)));
                self.set_tool(ToolKind::Scenario);
            }
            Target::Tag(id) => {
                self.set_tool(ToolKind::Tags);
                self.run(Action::Tag(TagAction::Select(id)));
            }
        }
    }
}

impl super::App {
    /// Whether the compile `draft` sent to write the map, as it still
    /// reads, has written it.
    pub(crate) fn script_draft_saved(&self, draft: &nav::Draft) -> bool {
        draft.asked.is_some_and(|a| {
            a.apply && a.revision == draft.revision && a.compile == self.scripts.compiles
        }) && matches!(&self.scripts.compile, Some(super::script_edit::Outcome::Done(r)) if r.applied)
    }

    /// The HaloScript drafts holding text no map has, by their keys (the
    /// map, global or script, and name; [`nav::Key::title`] in words).
    pub(crate) fn unsaved_script_drafts(&self) -> Vec<nav::Key> {
        let loaded = self.scripts_loaded().ok();
        self.scripts
            .drafts
            .borrow()
            .iter()
            .filter(|(key, draft)| {
                let now = loaded
                    .as_ref()
                    .filter(|l| l.map == key.map)
                    .and_then(|l| l.entries.iter().find(|e| nav::Key::of(&l.map, e) == **key))
                    .map(|e| e.source.source.as_str());
                draft.unsaved(now) && !self.script_draft_saved(draft)
            })
            .map(|(key, _)| key.clone())
            .collect()
    }

    #[cfg(feature = "native")]
    /// Shows the HaloScript draft `key` in the Scripts tool: the tool in
    /// front with that global or script selected, so its draft is the text
    /// shown (the unsaved-edits list's Review). Refused, with what to do,
    /// while another map is open or the definition is gone; nothing moves
    /// then.
    pub(crate) fn reveal_script_draft(&mut self, key: &nav::Key) -> Result<(), String> {
        let kind = if key.global { "global" } else { "script" };
        self.sync_scripts();
        let find = |app: &Self| -> Result<Item, String> {
            let l = app.scripts_loaded().map_err(|e| {
                format!("{} is not open ({e}): open {}, then Review shows its {kind} {}", key.map, key.map, key.name)
            })?;
            if l.map != key.map {
                let (open, map, name) = (&l.map, &key.map, &key.name);
                return Err(format!("{open} is open, not {map}: open {map}, then Review shows its {kind} {name}"));
            }
            l.entries
                .iter()
                .find(|e| nav::Key::of(&l.map, e) == *key)
                .map(|e| e.source.item)
                .ok_or_else(|| format!("{} has no {kind} {} now: the draft is kept, and goes with the exit", key.map, key.name))
        };
        find(&*self)?;
        self.bring_tool_forward(super::ToolKind::Scripts);
        // Bringing the tool forward may read the map's scripts again.
        let item = find(&*self)?;
        self.scripts.selected = Some(item);
        Ok(())
    }
}

#[cfg(test)]
#[path = "scripts_tests.rs"]
pub(crate) mod tests;
