//! Writes a compiled cinematic into the map's scenario: its camera points,
//! cutscene flags, the actors the document brings, and its scripts. The
//! sounds made of its mixes and the animations of its walks join the map with
//! it (docs/apps/studio/cinematics.md, "In a built map").
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use hs::{Catalog, Node, Options, type_names as ty};
use map::build::{Block, Fixup, FixupKind, TagSet};
use map::{FourCC, TagId};
use tags::object::{OBJECT_TYPES, ObjectType};
use tags::repo::TagKey;

use super::{Cinematic, Compiled, Files, Held, NAME_MAX, Quiet, Start, Title, lamps, mixes, walks};
use crate::animation::alone;
use crate::build::Cx;
use crate::strings::extend_list;

const SCNR: FourCC = FourCC(*b"scnr");
const SND: FourCC = FourCC(*b"snd!");
const JMAD: FourCC = FourCC(*b"jmad");

/// `snd!`: which extra info has the sound's mouth, and none, as in every
/// sound without one (docs/formats/tags/sound.md, "Extra infos and mouth
/// curves").
const EXTRA_INFO: usize = 0xe;
const NO_EXTRA_INFO: u16 = u16::MAX;

/// A block or data reference of the scenario: its place in the root, and
/// how long an element is.
#[derive(Clone, Copy)]
pub(super) struct Place {
    at: u32,
    stride: usize,
}

pub(super) const fn place(at: u32, stride: usize) -> Place {
    Place { at, stride }
}

const OBJECT_NAMES: Place = place(0x48, 0x24);
const RECORDINGS: Place = place(0x110, 0x34);
const STRINGS: Place = place(0x1b0, 1);
const SCRIPTS: Place = place(0x1b8, hs::Script::SIZE);
const GLOBALS: Place = place(0x1c0, hs::Global::SIZE);
const REFERENCES: Place = place(0x1c8, hs::Reference::SIZE);
const FLAGS: Place = place(0x1e0, 0x38);
const POINTS: Place = place(0x1e8, 0x40);
const TITLES: Place = place(0x1f0, 0x24);
const NODES: Place = place(0x238, Node::SIZE);

/// The scenario's string lists: the words of its titles, and its subtitles
/// (`0x13c882` and `0x13cb62` read them).
const TITLE_WORDS: u32 = 0x200;
pub(super) const SUBTITLE_WORDS: u32 = 0x358;
pub(super) const SUBTITLE_LIST: &str = "cinematics\\subtitles";

/// An object palette's element.
const PALETTE: usize = 0x28;
/// A script node's data word, which may name a tag or a string.
const NODE_DATA: u32 = 0x10;
/// The most rows a 16-bit index reaches.
const ROWS_MAX: usize = i16::MAX as usize;
/// The most object names the game looks through.
const NAMES_MAX: usize = map::limits::Limits::ENGINE.object_names;

/// A unit's name for the marker of its right hand.
const RIGHT_HAND: u32 = 0x158;

/// The script calls that play an animation: the actor, the graph, the
/// animation.
const ANIMATES: [u16; 5] = [201, 202, 203, 204, 206];

/// One block of the scenario, taken out to be read and added to.
#[derive(Clone)]
pub(super) struct Table {
    place: Place,
    pub(super) rows: Block,
}

impl Table {
    pub(super) fn read(root: &Block, place: Place) -> Result<Self, String> {
        let why = |what: &str| format!("the scenario's block at {:#x} {what}", place.at);
        let Some(fixup) = root.fixups.iter().find(|f| f.offset == place.at) else {
            let at = place.at as usize;
            let there = root
                .bytes
                .get(at..at + 8)
                .ok_or_else(|| why("is past its end"))?;
            if there != [0; 8] {
                return Err(why("isn't laid out in the tag"));
            }
            let rows = Block::new(Vec::new());
            return Ok(Self { place, rows });
        };
        let (count, child) = match &fixup.kind {
            FixupKind::Block { count, child } => (*count as usize, child),
            FixupKind::Data(child) => (child.bytes.len(), child),
            _ => return Err(why("isn't the tag's own")),
        };
        let mut rows = child.clone();
        // Its rows are about to differ from any copy it shared.
        rows.share = None;
        if rows.bytes.len() < count * place.stride {
            return Err(why("is shorter than its count"));
        }
        rows.bytes.truncate(count * place.stride);
        Ok(Self { place, rows })
    }

    fn len(&self) -> usize {
        self.rows.bytes.len() / self.place.stride
    }

    fn row(&self, i: usize) -> &[u8] {
        &self.rows.bytes[i * self.place.stride..][..self.place.stride]
    }

    /// The name a row holds from `from`: 32 bytes, ended by a NUL.
    fn name(&self, i: usize, from: usize) -> String {
        let bytes = &self.row(i)[from..from + 32];
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        String::from_utf8_lossy(&bytes[..end]).into_owned()
    }

    fn names(&self, from: usize) -> Vec<String> {
        (0..self.len()).map(|i| self.name(i, from)).collect()
    }

    /// Adds a row and gives its index.
    fn push(&mut self, row: Block) -> usize {
        let index = self.len();
        let base = self.rows.bytes.len() as u32;
        self.rows.bytes.extend(row.bytes);
        self.rows
            .fixups
            .extend(row.fixups.into_iter().map(|f| Fixup {
                offset: f.offset + base,
                kind: f.kind,
            }));
        index
    }

    /// The row whose tag reference, at its start, is `id`.
    fn naming(&self, id: TagId) -> Option<usize> {
        self.rows
            .fixups
            .iter()
            .find(|f| f.kind == FixupKind::TagRef(id) && f.offset as usize % self.place.stride == 0)
            .map(|f| f.offset as usize / self.place.stride)
    }

    fn write(self, root: &mut Block) {
        let count = self.len() as u32;
        let kept = root.fixups.iter().position(|f| f.offset == self.place.at);
        if count == 0 {
            if let Some(i) = kept {
                root.fixups.remove(i);
            }
            return;
        }
        let kind = if self.place.at == STRINGS.at {
            FixupKind::Data(self.rows)
        } else {
            FixupKind::Block {
                count,
                child: self.rows,
            }
        };
        match kept {
            Some(i) => root.fixups[i].kind = kind,
            None => {
                root.fixup(self.place.at, kind);
            }
        }
    }
}

/// `name` in the 32 bytes at `at`.
fn put_name(row: &mut Block, at: usize, name: &str) {
    row.bytes[at..at + name.len()].copy_from_slice(name.as_bytes());
}

fn put_floats(row: &mut Block, at: usize, values: &[f32]) {
    for (i, v) in values.iter().enumerate() {
        row.put_f32(at + 4 * i, *v);
    }
}

/// The tag group a script type names.
pub(crate) fn group_of(t: u16) -> Option<FourCC> {
    Some(FourCC(match t {
        ty::SOUND => SND.0,
        ty::EFFECT => *b"effe",
        ty::LOOPING_SOUND => *b"lsnd",
        ty::ANIMATION_GRAPH => JMAD.0,
        ty::DAMAGE_EFFECT => *b"jpt!",
        ty::BITMAP => *b"bitm",
        ty::RENDER_MODEL => *b"mode",
        _ => return None,
    }))
}

/// What a person calls a thing of a script type.
fn called(t: u16) -> &'static str {
    match t {
        ty::CUTSCENE_FLAG => "cutscene flag",
        ty::CUTSCENE_CAMERA_POINT => "camera point",
        ty::CUTSCENE_TITLE => "cutscene title",
        ty::CUTSCENE_RECORDING => "recording",
        ty::SOUND => "sound",
        ty::EFFECT => "effect",
        ty::LOOPING_SOUND => "looping sound",
        ty::ANIMATION_GRAPH => "animation graph",
        ty::DAMAGE_EFFECT => "damage effect",
        ty::BITMAP => "bitmap",
        ty::RENDER_MODEL => "model",
        ty::OBJECT_NAME => "object",
        ty::UNIT_NAME => "biped or vehicle",
        ty::VEHICLE_NAME => "vehicle",
        ty::WEAPON_NAME => "weapon",
        ty::DEVICE_NAME => "device",
        ty::SCENERY_NAME => "scenery",
        _ => "thing",
    }
}

/// Whether an object of engine type `object` is one of name type `t`.
fn takes(t: u16, object: i16) -> bool {
    match t {
        ty::OBJECT_NAME => true,
        ty::UNIT_NAME => matches!(object, 0 | 1),
        ty::VEHICLE_NAME => object == 1,
        ty::WEAPON_NAME => object == 2,
        ty::DEVICE_NAME => matches!(object, 7..=9),
        ty::SCENERY_NAME => object == 6,
        _ => false,
    }
}

/// What a script may name in the map.
struct Names<'a> {
    set: &'a TagSet,
    /// Each name with its object's type.
    objects: Vec<(String, i16)>,
    flags: Vec<String>,
    points: Vec<String>,
    titles: Vec<String>,
    /// The document's own titles, by name in lower case. They go before the
    /// map's.
    own_titles: BTreeMap<String, usize>,
    recordings: Vec<String>,
    /// The sounds and animation graphs this cinematic brings, which join the
    /// map once nothing stands in the way.
    coming: BTreeSet<TagKey>,
    /// What was asked for and isn't there, by script type.
    missing: RefCell<BTreeSet<(u16, String)>>,
}

impl Names<'_> {
    /// The value of the literal `token` where type `t` is wanted.
    fn find(&self, t: u16, token: &[u8]) -> Option<u32> {
        let name = std::str::from_utf8(token).ok()?;
        let named = matches!(t, ty::CUTSCENE_FLAG..=ty::CUTSCENE_RECORDING)
            || matches!(t, ty::OBJECT_NAME..=ty::SCENERY_NAME)
            || group_of(t).is_some();
        if name == "none" && (named || matches!(t, ty::OBJECT..ty::OBJECT_NAME)) {
            return Some(u32::MAX);
        }
        let index = |names: &[String]| {
            let at = names.iter().position(|n| n.eq_ignore_ascii_case(name))?;
            Some(at as u32)
        };
        let found = match t {
            // The build writes the string's own number once it has one.
            ty::STRING_ID => Some(0),
            ty::CUTSCENE_FLAG => index(&self.flags),
            ty::CUTSCENE_CAMERA_POINT => index(&self.points),
            ty::CUTSCENE_TITLE => match self.own_titles.get(&name.to_ascii_lowercase()) {
                Some(at) => Some(*at as u32),
                None => index(&self.titles),
            },
            ty::CUTSCENE_RECORDING => index(&self.recordings),
            ty::OBJECT_NAME..=ty::SCENERY_NAME => self
                .objects
                .iter()
                .position(|(n, object)| n.eq_ignore_ascii_case(name) && takes(t, *object))
                .map(|i| 0xffff_0000 | i as u32),
            // As a string's: its number is written once it has one.
            _ if self.is_coming(t, name) => Some(0),
            _ => self.tag(t, name).map(|id| id.0),
        };
        if found.is_none() && named {
            self.missing.borrow_mut().insert((t, name.to_owned()));
        }
        found
    }

    fn is_coming(&self, t: u16, path: &str) -> bool {
        group_of(t).is_some_and(|group| self.coming.contains(&Cx::key(group, path)))
    }

    fn tag(&self, t: u16, path: &str) -> Option<TagId> {
        let key = Cx::key(group_of(t)?, path);
        self.set.find(key.group, &key.path)
    }

    /// Why `source` doesn't compile here: what is missing first, by what
    /// it is, then the rest with their lines.
    fn why_not(&self, source: &str, messages: &[hs::Message]) -> Vec<String> {
        let missing = self.missing.borrow();
        let told = |m: &hs::Message| {
            m.code == "name.unresolved"
                && missing
                    .iter()
                    .any(|(_, name)| m.text.contains(&format!("`{name}`")))
        };
        let gone = missing
            .iter()
            .map(|(t, name)| format!("no {} {name:?}", called(*t)));
        let rest = messages
            .iter()
            .filter(|m| !told(m))
            .map(|m| said(source, m));
        gone.chain(rest).collect()
    }
}

/// The scenario's blocks a cinematic adds to.
struct Level {
    root: Block,
    objects: Table,
    flags: Table,
    points: Table,
    titles: Table,
    /// The titles the map had, by their string IDs.
    title_names: Vec<String>,
    own_titles: BTreeMap<String, usize>,
    recordings: Vec<String>,
    /// What stands in the way.
    problems: Vec<String>,
}

impl Level {
    fn new(root: Block) -> Result<Self, String> {
        let titles = Table::read(&root, TITLES)?;
        Ok(Self {
            objects: Table::read(&root, OBJECT_NAMES)?,
            flags: Table::read(&root, FLAGS)?,
            points: Table::read(&root, POINTS)?,
            recordings: Table::read(&root, RECORDINGS)?.names(0),
            title_names: string_names(&titles),
            titles,
            own_titles: BTreeMap::new(),
            problems: Vec::new(),
            root,
        })
    }

    /// Adds a place unless the map has it already. The same name for
    /// another place is a problem.
    fn place(&mut self, flag: bool, name: &str, values: &[f32]) {
        let (table, from, what) = if flag {
            (&mut self.flags, 0x24, "cutscene flag")
        } else {
            (&mut self.points, 0x28, "camera point")
        };
        let mut row = Block::zeroed(table.place.stride);
        put_name(&mut row, 4, name);
        // The orientation follows the position, in both.
        put_floats(&mut row, from, values);
        let taken = table
            .names(4)
            .iter()
            .position(|n| n.eq_ignore_ascii_case(name));
        match taken {
            None => {
                table.push(row);
            }
            Some(i)
                if table.row(i)[from..from + 4 * values.len()]
                    == row.bytes[from..][..4 * values.len()] => {}
            Some(_) => self
                .problems
                .push(format!("it has a {what} {name:?} already, somewhere else")),
        }
    }

    /// Adds a title as the campaign's own chapter titles are: at the right of
    /// the bottom bar, in white subtitle letters.
    fn title(&mut self, id: &str, title: &Title) {
        /// Top, left, bottom and right, as every campaign level writes them.
        /// Bounds of no size mean the HUD globals' own place, which the
        /// multiplayer maps leave empty: nothing would be drawn.
        const BOUNDS: [u16; 4] = [422, 0, 480, 590];
        const RIGHT: u16 = 1;
        const SUBTITLE_FONT: u16 = 9;
        const WHITE: u32 = 0x00ff_ffff;
        if self.titles.len() >= ROWS_MAX {
            self.problems.push("no room for another title in it".into());
            return;
        }
        let [come, stay, go] = title.seconds;
        let mut row = Block::zeroed(TITLES.stride);
        row.string_id(0, id);
        for (at, side) in (4..).step_by(2).zip(BOUNDS) {
            row.put_u16(at, side);
        }
        row.put_u16(0xc, RIGHT)
            .put_u16(0xe, SUBTITLE_FONT)
            .put_u32(0x10, WHITE);
        // The game counts to the fade out from the title's start.
        put_floats(&mut row, 0x18, &[come, come + stay, go]);
        let at = self.titles.push(row);
        self.own_titles.insert(title.name.to_ascii_lowercase(), at);
    }

    /// Places an actor's object, made only when a script says so.
    fn actor(&mut self, set: &TagSet, actor: &cine_edit::timeline::Actor) -> Result<(), String> {
        let Some((group, path)) = actor.tag_parts() else {
            return Ok(());
        };
        let Some((kind, (at, palette, stride))) = OBJECT_TYPES
            .iter()
            .find(|t| t.group == group)
            .and_then(|t| Some((*t, t.placement?)))
        else {
            self.problems
                .push(format!("a {group} isn't something a map has places for"));
            return Ok(());
        };
        let key = Cx::key(FourCC(four(&kind)), path);
        let Some(id) = set.find(key.group, &key.path) else {
            self.problems.push(format!("no tag {key}"));
            return Ok(());
        };
        let names = self.objects.names(0);
        if names.iter().any(|n| n.eq_ignore_ascii_case(&actor.object)) {
            self.problems.push(format!(
                "it has an object {:?} already: give the actor's another name, or no tag",
                actor.object
            ));
            return Ok(());
        }
        let mut choices = Table::read(&self.root, place(palette.into(), PALETTE))?;
        let mut placed = Table::read(&self.root, place(at.into(), stride.into()))?;
        let choice = choices.naming(id).unwrap_or_else(|| {
            let mut row = Block::zeroed(PALETTE);
            row.tag_ref(0, id);
            choices.push(row)
        });
        if placed.len().max(choice).max(names.len()) >= ROWS_MAX {
            self.problems
                .push(format!("no room for another {group} in it"));
            return Ok(());
        }

        let mut row = Block::zeroed(stride.into());
        row.put_u16(0, choice as u16)
            .put_u16(2, names.len() as u16)
            // Not there until a script makes it.
            .put_u32(4, 1);
        put_floats(&mut row, 8, &actor.position.map(|v| v as f32));
        row.put_f32(0x14, actor.yaw as f32)
            .put_u32(0x28, self.free_id()?)
            // No structure or folder of its own.
            .put_u16(0x2c, 0xffff)
            .put_u16(0x32, 0xffff);
        row.bytes[0x2e] = kind.index as u8;
        // Placed by an editor.
        row.bytes[0x2f] = 1;
        let index = placed.push(row);

        let mut name = Block::zeroed(OBJECT_NAMES.stride);
        put_name(&mut name, 0, &actor.object);
        name.put_u16(0x20, kind.index).put_u16(0x22, index as u16);
        self.objects.push(name);
        choices.write(&mut self.root);
        placed.write(&mut self.root);
        Ok(())
    }

    /// Says when lamps can't be placed: a name is taken, or there are too many.
    fn room_for(&mut self, lamps: &[lamps::Made]) {
        if lamps.is_empty() {
            return;
        }
        let names = self.objects.names(0);
        for lamp in lamps {
            if names.iter().any(|n| n.eq_ignore_ascii_case(&lamp.object)) {
                self.problems
                    .push(format!("it has an object {:?} already", lamp.object));
            }
        }
        let all = names.len() + lamps.len();
        if all > NAMES_MAX {
            self.problems.push(format!(
                "no room for its lights: with them the map has {all} named objects, and the game takes {NAMES_MAX}. A light that changes needs one for each step"
            ));
        }
    }

    /// The tag of a biped or vehicle the scenario places, by its name.
    fn unit(&self, object: &str) -> Option<TagId> {
        let names = self.objects.names(0);
        let named = names.iter().position(|n| n.eq_ignore_ascii_case(object))?;
        let row = self.objects.row(named);
        let kind = tags::bytes::u16_at(row, 0x20);
        let kind = OBJECT_TYPES
            .iter()
            .find(|t| t.index == kind && t.index <= 1)?;
        let (at, palette, stride) = kind.placement?;
        let placed = Table::read(&self.root, place(at.into(), stride.into())).ok()?;
        let index = usize::from(tags::bytes::u16_at(row, 0x22));
        if index >= placed.len() {
            return None;
        }
        let choice = usize::from(tags::bytes::u16_at(placed.row(index), 0));
        let choices = Table::read(&self.root, place(palette.into(), PALETTE)).ok()?;
        choices.rows.fixups.iter().find_map(|f| match f.kind {
            FixupKind::TagRef(id) if f.offset as usize == choice * PALETTE => Some(id),
            _ => None,
        })
    }

    /// The lowest object number no placement has: the engine tells them
    /// apart by it.
    fn free_id(&self) -> Result<u32, String> {
        let mut used = BTreeSet::new();
        for (at, _, stride) in OBJECT_TYPES.iter().filter_map(|t| t.placement) {
            let table = Table::read(&self.root, place(at.into(), stride.into()))?;
            used.extend((0..table.len()).map(|i| word(table.row(i), 0x28)));
        }
        (1..=i32::MAX as u32)
            .find(|id| !used.contains(id))
            .ok_or_else(|| "the scenario has no object number left".to_owned())
    }

    fn names<'a>(&self, set: &'a TagSet) -> Names<'a> {
        let object = |i| {
            (
                self.objects.name(i, 0),
                word(self.objects.row(i), 0x20) as i16,
            )
        };
        Names {
            set,
            objects: (0..self.objects.len()).map(object).collect(),
            flags: self.flags.names(4),
            points: self.points.names(4),
            titles: self.title_names.clone(),
            own_titles: self.own_titles.clone(),
            recordings: self.recordings.clone(),
            coming: BTreeSet::new(),
            missing: RefCell::default(),
        }
    }
}

fn word(bytes: &[u8], at: usize) -> u32 {
    tags::bytes::u32_at(bytes, at)
}

fn four(kind: &ObjectType) -> [u8; 4] {
    let mut group = [b' '; 4];
    for (to, from) in group.iter_mut().zip(kind.group.bytes()) {
        *to = from;
    }
    group
}

/// The scenario's script tables.
pub(crate) struct Scripts {
    nodes: Table,
    strings: Table,
    scripts: Table,
    globals: Table,
    references: Table,
    pub(crate) all: hs::Scenario,
}

impl Scripts {
    pub(crate) fn read(root: &Block) -> Result<Self, String> {
        let nodes = Table::read(root, NODES)?;
        let strings = Table::read(root, STRINGS)?;
        let scripts = Table::read(root, SCRIPTS)?;
        let globals = Table::read(root, GLOBALS)?;
        let references = Table::read(root, REFERENCES)?;
        let all = hs::Scenario::from_tables(
            &nodes.rows.bytes,
            strings.rows.bytes.clone(),
            &scripts.rows.bytes,
            &globals.rows.bytes,
            &references.rows.bytes,
        )
        .map_err(|e| format!("the map's scripts: {e}"))?;
        Ok(Self {
            nodes,
            strings,
            scripts,
            globals,
            references,
            all,
        })
    }

    fn has(&self, name: &str) -> bool {
        let scripts = self.all.scripts().iter();
        scripts
            .filter_map(|s| s.name().ok())
            .any(|n| n.eq_ignore_ascii_case(name))
    }

    /// `stem` and an ending, as long as a name gets, that no script has.
    fn free_name(&self, stem: &str) -> String {
        let mut n = 1;
        loop {
            let end = if n == 1 {
                "_start".to_owned()
            } else {
                format!("_start{n}")
            };
            let mut name: String = stem.chars().take(NAME_MAX - end.len()).collect();
            name += &end;
            if !self.has(&name) {
                return name;
            }
            n += 1;
        }
    }

    /// Writes `after`, which grew out of the map's own scripts, over them.
    /// A new literal that names a tag or a string is left for the map's
    /// writer to fill in, as the old ones are: as the map's own of that type
    /// and path is, else by `tag`, which finds the tag by the two.
    pub(crate) fn write(
        mut self,
        after: &hs::Scenario,
        tag: &dyn Fn(u16, &str) -> Option<TagId>,
        root: &mut Block,
    ) -> Result<(), String> {
        let named = |n: &Node| {
            n.live() && n.atom() && !n.global() && n.value_type() != 2 && n.opcode() >= ty::STRING_ID && n.data() != u32::MAX
        };
        // A slot a changed script gave up may hold another literal.
        let same = |i: usize| {
            let says = |n: &Node| (n.live(), n.atom(), n.global(), n.opcode(), n.string_offset(), n.data());
            let (was, now) = (self.all.nodes().get(i), after.nodes().get(i));
            was.is_some_and(|w| w.live() && now.is_some_and(|n| says(w) == says(n)))
        };
        let stride = Node::SIZE as u32;
        let mut fixups = std::mem::take(&mut self.nodes.rows.fixups);
        let mut own: BTreeMap<(u16, &str), FixupKind> = BTreeMap::new();
        for f in fixups.iter().filter(|f| f.offset % stride == NODE_DATA) {
            if let Some(n) = self.all.nodes().get((f.offset / stride) as usize).filter(|n| named(n))
                && let Ok(token) = self.all.string(n.string_offset())
            {
                own.entry((n.opcode(), token)).or_insert_with(|| f.kind.clone());
            }
        }
        fixups.retain(|f| same((f.offset / stride) as usize));
        let mut tags = BTreeSet::new();
        for (i, n) in after.nodes().iter().enumerate() {
            if same(i) || !named(n) {
                continue;
            }
            let offset = i as u32 * stride + NODE_DATA;
            let token = after.string(n.string_offset()).map_err(|e| e.to_string())?;
            if let Some(kind) = own.get(&(n.opcode(), token)) {
                if let FixupKind::TagId(id) = kind {
                    tags.insert(*id);
                }
                fixups.push(Fixup { offset, kind: kind.clone() });
            } else if n.opcode() == ty::STRING_ID {
                let kind = FixupKind::StringId(token.to_owned());
                fixups.push(Fixup { offset, kind });
            } else if group_of(n.opcode()).is_some() {
                let id = tag(n.opcode(), token)
                    .ok_or_else(|| format!("no {} {token:?}", called(n.opcode())))?;
                tags.insert(id);
                let kind = FixupKind::TagId(id);
                fixups.push(Fixup { offset, kind });
            }
        }
        for id in tags {
            if self.references.naming(id).is_none() {
                let mut row = Block::zeroed(REFERENCES.stride);
                row.tag_ref(0, id);
                self.references.push(row);
            }
        }
        // The references are the ones above: the compiler adds none.
        let [nodes, strings, scripts, globals, _] = after.table_bytes();
        self.nodes.rows.bytes = nodes.2;
        self.nodes.rows.fixups = fixups;
        self.strings.rows.bytes = strings.2;
        self.scripts.rows.bytes = scripts.2;
        self.globals.rows.bytes = globals.2;
        for table in [
            self.nodes,
            self.strings,
            self.scripts,
            self.globals,
            self.references,
        ] {
            table.write(root);
        }
        Ok(())
    }
}

/// The string ID at the start of each row.
pub(super) fn string_names(table: &Table) -> Vec<String> {
    let mut names = vec![String::new(); table.len()];
    for f in &table.rows.fixups {
        if let FixupKind::StringId(name) = &f.kind
            && f.offset as usize % table.place.stride == 0
        {
            names[f.offset as usize / table.place.stride] = name.clone();
        }
    }
    names
}

/// The marker of the hand `object` holds a weapon in, by its tag. An elite's
/// is not called what a person's is.
fn hand(cx: &Cx<'_>, level: &Level, object: &str) -> Option<String> {
    let unit = cx.read_block(level.unit(object)?).ok()?;
    unit.fixups.into_iter().find_map(|f| match f.kind {
        FixupKind::StringId(name) if f.offset == RIGHT_HAND && !name.is_empty() => Some(name),
        _ => None,
    })
}

fn has_words(title: &Title) -> bool {
    !title.text.trim().is_empty()
}

/// Adds `rows` to the string list the scenario names at `at`, or to a new one
/// at `path`.
pub(super) fn words(
    cx: &mut Cx<'_>,
    root: &mut Block,
    at: u32,
    path: &str,
    rows: &[(String, String)],
) -> Result<(), String> {
    if rows.is_empty() {
        return Ok(());
    }
    let list = root.fixups.iter().find_map(|f| match f.kind {
        FixupKind::TagRef(id) if f.offset == at && id != TagId::NULL => Some(id),
        _ => None,
    });
    let id = extend_list(cx, list, path, rows)?;
    if list.is_none() {
        root.fixups.retain(|f| f.offset != at);
        root.tag_ref(at, id);
    }
    Ok(())
}

/// `source` without the titles that have no words, here or in the map, and
/// their names.
fn without_titles(compiled: &Compiled, titles: &[String]) -> (String, Vec<String>) {
    let lost: Vec<&str> = compiled
        .titles
        .iter()
        .filter(|t| !has_words(t))
        .map(|t| t.name.as_str())
        .filter(|name| !titles.iter().any(|t| t.eq_ignore_ascii_case(name)))
        .collect();
    let sets_lost = |line: &str| {
        line.trim()
            .strip_prefix("(cinematic_set_title ")
            .and_then(|l| l.strip_suffix(')'))
            .is_some_and(|name| lost.iter().any(|l| l.eq_ignore_ascii_case(name)))
    };
    let source = compiled
        .source
        .lines()
        .filter(|l| !sets_lost(l))
        .flat_map(|l| [l, "\n"])
        .collect();
    (source, lost.into_iter().map(str::to_owned).collect())
}

/// The animations of a graph and of the graphs it takes more from. None
/// when one can't be read here.
fn animations(cx: &Cx<'_>, graph: TagId) -> Option<BTreeSet<String>> {
    const ANIMATIONS: Place = place(0x2c, 0x6c);
    let (mut names, mut seen) = (BTreeSet::new(), BTreeSet::new());
    let mut next = vec![graph];
    while let Some(id) = next.pop() {
        if !seen.insert(id) {
            continue;
        }
        let root = cx.read_block(id).ok()?;
        let table = Table::read(&root, ANIMATIONS).ok()?;
        for f in &table.rows.fixups {
            if let FixupKind::StringId(name) = &f.kind
                && f.offset as usize % ANIMATIONS.stride == 0
            {
                names.insert(name.to_ascii_lowercase());
            }
        }
        next.extend(root.fixups.iter().filter_map(|f| match f.kind {
            FixupKind::TagRef(id) if f.offset == 0 && id != TagId::NULL => Some(id),
            _ => None,
        }));
        next.extend(alone::inherited(&root).ok()?);
    }
    Some(names)
}

/// The animations the new scripts play that their graphs haven't got.
fn missing_animations(
    cx: &Cx<'_>,
    after: &hs::Scenario,
    new: usize,
    names: &Names<'_>,
) -> Vec<String> {
    let mut asked = BTreeSet::new();
    let roots = after.scripts()[new..].iter().map(|s| s.root());
    for at in after.reachable(roots).unwrap_or_default() {
        let Ok(hs::Expression::Call {
            function, children, ..
        }) = after.expression(at)
        else {
            continue;
        };
        if !ANIMATES.contains(&function) {
            continue;
        }
        let words: Vec<String> = children
            .filter_map(|c| after.node(c.ok()?).ok())
            .map(|n| {
                after
                    .string(n.string_offset())
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect();
        if let [_, graph, animation, ..] = &words[..] {
            asked.insert((graph.clone(), animation.clone()));
        }
    }
    asked
        .into_iter()
        .filter(|(graph, animation)| {
            let id = names.tag(ty::ANIMATION_GRAPH, graph);
            id.and_then(|id| animations(cx, id))
                .is_some_and(|all| !all.contains(&animation.to_ascii_lowercase()))
        })
        .map(|(graph, animation)| format!("no animation {animation:?} in {graph}"))
        .collect()
}

/// Puts `doc` in the map being built. Everything that stands in the way is
/// named at once, and then the map is as it was.
pub(super) fn install(cx: &mut Cx<'_>, doc: &Cinematic, files: &Files) -> Result<(), String> {
    let id = cx.set.scenario;
    let path = (cx.set.slots.iter())
        .find(|s| s.tag.as_ref().is_some_and(|t| t.id == id))
        .and_then(|s| s.name.clone())
        .ok_or("the map has no scenario")?;
    let key = TagKey::new(SCNR, path);
    let root = cx.read_owned_block(id)?;
    let compiled = doc.compiled();

    let scripts = Scripts::read(&root)?;
    let mut level = Level::new(root)?;
    let (mut source, lost_titles) = without_titles(&compiled, &level.title_names);
    // A string's name has the script's in front, so it is the map's only one.
    let titles: Vec<(String, String)> = compiled
        .titles
        .iter()
        .filter(|t| has_words(t))
        .map(|t| {
            let id = format!("{}_{}", doc.script, t.name);
            level.title(&id, t);
            (id, t.text.clone())
        })
        .collect();
    let subtitles: Vec<(String, String)> = compiled
        .subtitles
        .iter()
        .map(|s| (s.name.clone(), s.text.clone()))
        .collect();
    for p in &compiled.points {
        let values = [p.position, p.orientation].concat();
        level.place(false, &p.name, &values);
    }
    for f in &compiled.flags {
        let values = [&f.position[..], &f.facing[..]].concat();
        level.place(true, &f.name, &values);
    }
    for actor in doc.timeline.iter().flat_map(|t| &t.cast) {
        level.actor(cx.set, actor)?;
    }
    for held in &compiled.held {
        let weapon = cine_edit::timeline::Actor {
            name: held.object.clone(),
            object: held.object.clone(),
            tag: Some(format!("weap:{}", held.weapon)),
            position: held.position,
            yaw: 0.0,
        };
        level.actor(cx.set, &weapon)?;
        if let Some(hand) = hand(cx, &level, &held.by) {
            source = source.replace(&held.attach(Held::HAND), &held.attach(&hand));
        }
    }

    let mixed = compiled.sounds.iter().map(|s| &s.tag);
    let sounds = mixed.chain(compiled.quiet.iter().map(|q| &q.tag));
    let sounds = sounds.map(|tag| Cx::key(SND, tag));
    let graphs = compiled.walks.iter().map(|w| Cx::key(JMAD, &w.graph));
    let coming: BTreeSet<TagKey> = (sounds.chain(graphs))
        .chain(lamps::keys(&compiled))
        .collect();
    for key in &coming {
        if cx.find(key).is_some() {
            level.problems.push(format!("it has a {key} already"));
        }
    }
    // The script names the copy, so nothing else would miss the sound.
    for q in &compiled.quiet {
        if cx.find(&Cx::key(SND, &q.of)).is_none() {
            level.problems.push(format!("no sound {:?}", q.of));
        }
    }
    let unit = |object: &str| level.unit(object);
    let walked = walks::made(cx, &compiled.walks, unit).unwrap_or_else(|why| {
        level.problems.extend(why);
        Vec::new()
    });
    let made = mixes::made(&compiled.sounds, files).unwrap_or_else(|why| {
        level.problems.extend(why);
        Vec::new()
    });
    let lit = lamps::made(&compiled).unwrap_or_else(|why| {
        level.problems.push(why);
        Vec::new()
    });
    level.room_for(&lit);

    source += &compiled.end_source;
    for name in [&doc.script, &doc.end_script()] {
        if scripts.has(name) {
            level
                .problems
                .push(format!("it has a script {name:?} already"));
        }
    }
    match &doc.start {
        Start::Event => {}
        Start::Level => {
            let name = scripts.free_name(&doc.script);
            source += &format!("(script startup {name} ({}))\n", doc.script);
        }
        Start::Script { script } if !scripts.has(script) => {
            level.problems.push(format!("no script {script:?}"));
        }
        Start::Script { .. } => {}
    }

    let mut names = level.names(cx.set);
    names.coming = coming;
    // They are placed in this order once nothing stands in the way.
    let lamps = lit.iter().map(|l| (l.object.clone(), lamps::SCENERY as i16));
    names.objects.extend(lamps);
    let catalog = Catalog::of_map(&scripts.all).map_err(|e| format!("the map's scripts: {e}"))?;
    let find = |t: u16, _: &str, token: &[u8]| names.find(t, token);
    let options = Options {
        resolve: Some(&find),
        ..Options::default()
    };
    let mut problems = std::mem::take(&mut level.problems);
    let after = match hs::compile(&scripts.all, &catalog, &source, &options) {
        Ok(out) => out.scenario,
        Err(messages) => {
            for why in names.why_not(&source, &messages) {
                if !problems.contains(&why) {
                    problems.push(why);
                }
            }
            return Err(in_the_way(&problems));
        }
    };
    if !problems.is_empty() {
        return Err(in_the_way(&problems));
    }
    let after = match &doc.start {
        Start::Script { script } => after
            .calling_after(script, &doc.script)
            .map_err(|e| format!("start: {e}"))?,
        _ => after,
    };
    drop(names);

    for sound in &made {
        let take = crate::import::Part::of("", sound.clip.clone());
        crate::import::install(cx, &sound.tag, &[take], sound.class, Default::default())?;
    }
    for q in &compiled.quiet {
        quieted(cx, q)?;
    }
    walks::install(cx, &walked)?;
    for lamp in lit {
        let object = cine_edit::timeline::Actor {
            name: lamp.object.clone(),
            object: lamp.object.clone(),
            tag: Some(format!("scen:{}", lamp.tag)),
            position: lamp.position,
            yaw: 0.0,
        };
        lamps::install(cx, lamp)?;
        level.actor(cx.set, &object)?;
    }
    if !level.problems.is_empty() {
        return Err(in_the_way(&level.problems));
    }
    let names = level.names(cx.set);
    let mut notes = missing_animations(cx, &after, scripts.all.scripts().len(), &names);
    let mut root = std::mem::replace(&mut level.root, Block::new(Vec::new()));
    scripts.write(&after, &|t, path| names.tag(t, path), &mut root)?;
    drop(names);
    for table in [level.objects, level.flags, level.points, level.titles] {
        table.write(&mut root);
    }
    words(cx, &mut root, TITLE_WORDS, "cinematics\\titles", &titles)?;
    words(
        cx,
        &mut root,
        SUBTITLE_WORDS,
        SUBTITLE_LIST,
        &subtitles,
    )?;
    cx.touch(id)?;
    cx.write_block(id, &key, root)?;

    notes.extend(made.into_iter().filter_map(|sound| sound.note));
    notes.extend(lost_titles.iter().map(|t| {
        format!("the title {t:?} isn't shown: it has no words, and the map has none by that name")
    }));
    let lost = compiled.limits.iter().filter(|l| l.lost);
    notes.extend(lost.map(|l| match l.kind {
        Some(kind) => format!("{}: {}", kind.name(), l.why),
        None => l.why.clone(),
    }));
    if !notes.is_empty() {
        let why = format!(
            "package {:?} item {}: the cinematic {:?} is in the map, without all of it: {}",
            cx.package,
            cx.item,
            doc.title,
            notes.join("; ")
        );
        cx.note_skipped(why);
    }
    Ok(())
}

/// Adds the copy of a sound that moves no mouth: the same audio, without the
/// extra info.
fn quieted(cx: &mut Cx<'_>, quiet: &Quiet) -> Result<(), String> {
    let of = Cx::key(SND, &quiet.of);
    let id = cx.find(&of).ok_or_else(|| format!("no sound {:?}", quiet.of))?;
    let mut copy = cx.read_owned_block(id).map_err(|why| format!("{of}: {why}"))?;
    if copy.bytes.len() < tags::sound::SoundHeader::SIZE {
        return Err(format!("{of}: it is too short for a sound"));
    }
    copy.put_u16(EXTRA_INFO, NO_EXTRA_INFO);
    copy.share = None;
    cx.add_tag(&Cx::key(SND, &quiet.tag), copy)?;
    Ok(())
}

fn in_the_way(problems: &[String]) -> String {
    let mut why = format!("the map can't take the cinematic: {}", problems.join("; "));
    if problems.iter().any(|p| p.starts_with("no ")) {
        why += " (an item that adds one of these goes in the same package, or in one before it)";
    }
    why
}

/// A compiler's message with the line it is about.
fn said(source: &str, m: &hs::Message) -> String {
    let line = source.lines().nth(m.line.saturating_sub(1) as usize);
    format!("{} in {}", m.text, line.unwrap_or_default().trim())
}

/// What is wrong with the script of `compiled` whatever map it is for. What
/// a map's own scripts and names can put right is left to the build.
pub(super) fn check(compiled: &Compiled) -> Result<(), String> {
    let scripts = Scripts::read(&Block::zeroed(0x3e0))?;
    let catalog = Catalog::of_map(&scripts.all).map_err(|e| e.to_string())?;
    let find = |_: u16, _: &str, _: &[u8]| Some(0);
    let options = Options {
        resolve: Some(&find),
        ..Options::default()
    };
    let source = format!("{}{}", compiled.source, compiled.end_source);
    let Err(messages) = hs::compile(&scripts.all, &catalog, &source, &options) else {
        return Ok(());
    };
    let wrong: Vec<String> = messages
        .iter()
        .filter(|m| m.code != "call.unknown" && !m.code.starts_with("name."))
        .map(|m| said(&source, m))
        .collect();
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong.join("; "))
    }
}
