//! What a level's author changed of its encounters, in the level document:
//! the squad groups, the squads with their starting locations, the zones
//! with their firing positions and areas, the orders with their area sets,
//! the AI triggers with their conditions, and the characters a squad may be
//! made of.
//!
//! ```toml
//! [encounters]
//! hash = "0f1e2d3c4b5a6978"             # the map's own, hashed
//! listed = 2                            # its characters, counted
//! characters = ['char:objects\brute']   # the ones after them
//!
//! [encounters.lists.squads]
//! rows = 2
//! order = "0-1 +2"
//!
//! [[encounters.lists.squads.row]]
//! id = "+2"
//!
//! [encounters.lists.squads.row.set]
//! name = "brutes"
//! character = 'char:objects\brute'
//! initial_zone = 0
//!
//! [encounters.lists.squads.row.lists.starts]
//! ```
//!
//! A row is said as a placement's is, by its id and the fields that
//! changed. The map's own groups, squads, zones, areas and orders keep their
//! places, for scripts and orders name them by it, so a field that names one
//! of those is its number. A character, a weapon and a vehicle are named by
//! their tag.
//!
//! [`Encounters`] is the form both sides give theirs, as [`super::Level`] is
//! for the placements.
use super::*;

/// Which palette a field's number is a place in, by its field's name.
#[derive(Clone, Copy, Debug)]
pub struct Palettes<'a> {
    pub characters: &'a [Option<String>],
    pub weapons: &'a [Option<String>],
    pub vehicles: &'a [Option<String>],
}

impl Palettes<'_> {
    fn of(&self, f: &FieldDef) -> Option<&[Option<String>]> {
        match f.name {
            "character" => Some(self.characters),
            "initial weapon" | "initial secondary weapon" => Some(self.weapons),
            "vehicle" => Some(self.vehicles),
            _ => None,
        }
    }
}

impl Naming for Palettes<'_> {
    fn name(&self, f: &FieldDef, n: i64) -> Option<Val> {
        let palette = self.of(f)?;
        let at = usize::try_from(n).ok()?;
        let tag = palette.get(at)?.as_ref()?;
        let first = palette.iter().position(|p| p.as_ref() == Some(tag));
        (first == Some(at)).then(|| Val::Text(tag.clone()))
    }

    fn index(&self, f: &FieldDef, text: &str) -> Result<i64, String> {
        let palette = self
            .of(f)
            .ok_or_else(|| format!("{}: {text:?} is not a value it takes", key(f)))?;
        let at = palette.iter().position(|p| p.as_deref() == Some(text));
        at.map(|i| i as i64)
            .ok_or_else(|| format!("{}: the level has no \"{text}\"", key(f)))
    }
}

/// One list of the encounters. Its [`Shape::root`] is where its pair is in
/// the scenario, or in the element it is a list of.
pub struct List {
    pub shape: Shape,
    /// The names of [`Shape::texts`] that are 32 bytes of text and no string
    /// IDs.
    labels: &'static [u32],
    /// Lists inside an element that nobody edits. A row of the map has its
    /// own, and an added one none.
    pub kept: &'static [u32],
    pub nested: Vec<List>,
    /// Whether its rows may be taken out and change places.
    moves: bool,
}

/// The bytes of a label.
const LABEL: usize = 0x20;

/// One row: its element and the lists in it, in [`List::nested`]'s order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: RowId,
    pub element: Element,
    pub nested: Vec<Vec<Row>>,
}

/// A level's encounters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Encounters {
    /// The tags of the character palette, `group:path`; none for one that
    /// has no path.
    pub characters: Vec<Option<String>>,
    /// In [`lists`]' order.
    pub lists: Vec<Vec<Row>>,
}

/// The character palette's pair in the scenario, and its stride.
pub const CHARACTERS: (u32, u32) = (0x178, 0x8);

const GROUP: &[FieldDef] = &[
    field("parent", 0x20, FieldType::I16),
    field("initial orders", 0x22, FieldType::I16),
];
const SQUAD: &[FieldDef] = &[
    field("squad flags", 0x20, FieldType::U32),
    field("team", 0x24, FieldType::U16),
    field("squad group", 0x26, FieldType::I16),
    field("delay", 0x28, FieldType::F32),
    field("normal count", 0x2c, FieldType::I16),
    field("legendary count", 0x2e, FieldType::I16),
    field("major upgrade", 0x30, FieldType::U16),
    field("vehicle", 0x34, FieldType::I16),
    field("character", 0x36, FieldType::I16),
    field("initial zone", 0x38, FieldType::I16),
    field("initial weapon", 0x3c, FieldType::I16),
    field("initial secondary weapon", 0x3e, FieldType::I16),
    field("grenade type", 0x40, FieldType::U16),
    field("initial order", 0x42, FieldType::I16),
    field("placement script index", 0x70, FieldType::I16),
];
const START: &[FieldDef] = &[
    field("position", 0x4, FieldType::Vec3),
    field("reference frame", 0x10, FieldType::I16),
    field("facing", 0x14, FieldType::F32),
    field("pitch", 0x18, FieldType::F32),
    field("start flags", 0x1c, FieldType::U32),
    field("character", 0x20, FieldType::I16),
    field("initial weapon", 0x22, FieldType::I16),
    field("initial secondary weapon", 0x24, FieldType::I16),
    field("vehicle", 0x28, FieldType::I16),
    field("seat type", 0x2a, FieldType::U16),
    field("grenade type", 0x2c, FieldType::U16),
    field("swarm count", 0x2e, FieldType::I16),
    field("initial movement distance", 0x38, FieldType::F32),
    field("emitter vehicle", 0x3c, FieldType::I16),
    field("movement mode", 0x3e, FieldType::U16),
    field("placement script index", 0x60, FieldType::I16),
];
const ZONE: &[FieldDef] = &[
    field("zone flags", 0x20, FieldType::U32),
    field("manual bsp", 0x24, FieldType::I16),
];
const POSITION: &[FieldDef] = &[
    field("position", 0x0, FieldType::Vec3),
    field("reference frame", 0xc, FieldType::I16),
    field("position flags", 0xe, FieldType::U16),
    field("area", 0x10, FieldType::I16),
    field("cluster", 0x12, FieldType::I16),
    field("sector", 0x14, FieldType::U32),
    field("normal yaw", 0x18, FieldType::F32),
    field("normal pitch", 0x1c, FieldType::F32),
];
const AREA: &[FieldDef] = &[
    field("area flags", 0x20, FieldType::U32),
    field("mean", 0x24, FieldType::Vec3),
    field("reference frame", 0x30, FieldType::I16),
    field("deviation", 0x34, FieldType::F32),
    field("first firing position", 0x38, FieldType::I16),
    field("firing position count", 0x3a, FieldType::I16),
    field("manual reference frame", 0x7c, FieldType::I16),
];
const ORDER: &[FieldDef] = &[
    field("style", 0x20, FieldType::I16),
    field("flags", 0x24, FieldType::U32),
    field("force combat status", 0x28, FieldType::U16),
    field("script index", 0x4c, FieldType::I16),
    field("follow squad", 0x4e, FieldType::I16),
    field("follow radius", 0x50, FieldType::F32),
];
const AREA_REF: &[FieldDef] = &[
    field("kind", 0x0, FieldType::U16),
    field("zone", 0x4, FieldType::I16),
    field("area", 0x6, FieldType::I16),
];

const TRIGGER: &[FieldDef] = &[
    field("trigger flags", 0x20, FieldType::U32),
    field("combination rule", 0x24, FieldType::U16),
];
const CONDITION: &[FieldDef] = &[
    field("rule type", 0x0, FieldType::U16),
    field("squad", 0x2, FieldType::I16),
    field("squad group", 0x4, FieldType::I16),
    field("a", 0x6, FieldType::I16),
    field("x", 0x8, FieldType::F32),
    field("trigger volume", 0xc, FieldType::I16),
    field("exit condition script index", 0x30, FieldType::I16),
    field("flags", 0x34, FieldType::U32),
];
/// The list a document may leave out of its hash ([`hash`]).
const TRIGGERS: &str = "triggers";

fn list(
    name: &'static str,
    root: u32,
    stride: u32,
    fields: &'static [FieldDef],
    texts: &'static [(u32, &'static str)],
) -> List {
    List {
        shape: volume(name, root, stride, fields, texts),
        labels: &[],
        kept: &[],
        nested: Vec::new(),
        moves: false,
    }
}

/// The squad groups, the squads, the zones, the orders and the AI triggers.
pub fn lists() -> &'static [List] {
    static LISTS: LazyLock<Vec<List>> = LazyLock::new(|| {
        let starts = List {
            labels: &[0x40],
            moves: true,
            ..list(
                "starts",
                0x48,
                0x64,
                START,
                &[
                    (0x0, "name"),
                    (0x30, "actor_variant"),
                    (0x34, "vehicle_variant"),
                    (0x40, "placement_script"),
                ],
            )
        };
        let positions = List {
            moves: true,
            ..list("positions", 0x28, 0x20, POSITION, &[])
        };
        let areas = List {
            labels: &[0x0],
            kept: &[0x80],
            ..list("areas", 0x30, 0x88, AREA, &[(0x0, "name")])
        };
        let set = |name, root| List {
            moves: true,
            ..list(name, root, 0x8, AREA_REF, &[])
        };
        vec![
            List {
                labels: &[0x0],
                ..list("groups", 0x158, 0x24, GROUP, &[(0x0, "name")])
            },
            List {
                labels: &[0x0, 0x50],
                nested: vec![starts],
                ..list(
                    "squads",
                    0x160,
                    0x74,
                    SQUAD,
                    &[
                        (0x0, "name"),
                        (0x44, "vehicle_variant"),
                        (0x50, "placement_script"),
                    ],
                )
            },
            List {
                labels: &[0x0],
                nested: vec![positions, areas],
                ..list("zones", 0x168, 0x38, ZONE, &[(0x0, "name")])
            },
            List {
                labels: &[0x0, 0x2c],
                kept: &[0x64, 0x6c, 0x74],
                nested: vec![set("primary", 0x54), set("secondary", 0x5c)],
                ..list(
                    "orders",
                    0x240,
                    0x7c,
                    ORDER,
                    &[(0x0, "name"), (0x2c, "entry_script")],
                )
            },
            List {
                labels: &[0x0],
                nested: vec![List {
                    labels: &[0x10],
                    ..list("conditions", 0x28, 0x38, CONDITION, &[(0x10, "exit_condition_script")])
                }],
                ..list(TRIGGERS, 0x248, 0x30, TRIGGER, &[(0x0, "name")])
            },
        ]
    });
    &LISTS
}

/// The text of a label, when its bytes are what the text alone gives.
fn label(span: &[u8]) -> Option<&str> {
    let end = span.iter().position(|b| *b == 0)?;
    let plain =
        span[..end].iter().all(|b| (0x20..0x7f).contains(b)) && span[end..].iter().all(|b| *b == 0);
    (plain && end > 0)
        .then(|| std::str::from_utf8(&span[..end]).ok())
        .flatten()
}

impl List {
    /// Where the lists in a row are, edited or kept.
    pub fn pairs(&self) -> impl Iterator<Item = u32> + '_ {
        self.nested
            .iter()
            .map(|l| l.shape.root)
            .chain(self.kept.iter().copied())
    }

    /// The string IDs of a row, by offset.
    pub fn strings(&self) -> impl Iterator<Item = u32> + '_ {
        self.shape
            .texts
            .iter()
            .map(|(at, _)| *at)
            .filter(|at| !self.labels.contains(at))
    }

    /// A row's element from its bytes. `string` is the text of the string ID
    /// at an offset; one that has none stays as its bytes are.
    pub fn element(&self, bytes: &[u8], string: &dyn Fn(u32) -> Option<String>) -> Element {
        let mut out = Element {
            bytes: bytes.to_vec(),
            ..Element::default()
        };
        for at in self.strings() {
            if let Some(text) = string(at) {
                out.texts.insert(at, text);
                out.bytes[at as usize..][..4].fill(0);
            }
        }
        for at in self.labels {
            let span = &mut out.bytes[*at as usize..][..LABEL];
            if let Some(text) = label(span) {
                out.texts.insert(*at, text.to_owned());
                span.fill(0);
            }
        }
        for at in self.pairs() {
            out.bytes[at as usize..][..8].fill(0);
        }
        out
    }

    /// The bytes of [`Self::element`], with its string IDs and its lists
    /// left zero.
    pub fn bytes(&self, e: &Element) -> Result<Vec<u8>, String> {
        let mut out = e.bytes.clone();
        for at in self.labels {
            let Some(text) = e.texts.get(at) else {
                continue;
            };
            if text.len() >= LABEL {
                return Err(format!(
                    "{}: {text:?} is longer than {} letters",
                    self.shape.name,
                    LABEL - 1
                ));
            }
            out[*at as usize..][..text.len()].copy_from_slice(text.as_bytes());
        }
        for at in self.pairs() {
            out[at as usize..][..8].fill(0);
        }
        Ok(out)
    }

    /// The ids of the rows `now`, which were edited over the map's `was`.
    /// One of a list whose rows move is the map's row it equals, else the
    /// one in its place that no other is.
    pub fn ids(&self, now: &[Element], was: &[Element]) -> Vec<RowId> {
        let own = |i: usize| {
            if i < was.len() {
                RowId::Source(i as u32)
            } else {
                RowId::Added(i as u32)
            }
        };
        if !self.moves {
            return (0..now.len()).map(own).collect();
        }
        let mut used = vec![false; was.len()];
        let mut out: Vec<Option<RowId>> = vec![None; now.len()];
        for (i, e) in now.iter().enumerate() {
            if was.get(i) == Some(e) {
                used[i] = true;
                out[i] = Some(RowId::Source(i as u32));
            }
        }
        for (i, e) in now.iter().enumerate() {
            if out[i].is_none()
                && let Some(j) = (0..was.len()).find(|&j| !used[j] && was[j] == *e)
            {
                used[j] = true;
                out[i] = Some(RowId::Source(j as u32));
            }
        }
        let id = |(i, id): (usize, Option<RowId>)| {
            id.unwrap_or(if used.get(i) == Some(&false) {
                RowId::Source(i as u32)
            } else {
                RowId::Added(i as u32)
            })
        };
        out.into_iter().enumerate().map(id).collect()
    }

    fn blank(&self, id: RowId) -> Row {
        let element = Element {
            bytes: vec![0; self.shape.stride as usize],
            ..Element::default()
        };
        Row {
            id,
            element,
            nested: vec![Vec::new(); self.nested.len()],
        }
    }

    /// What the document can set of the rows, for a hash.
    fn say(&self, rows: &[Row], out: &mut Vec<u8>) {
        out.extend_from_slice(format!("{} {}\n", self.shape.name, rows.len()).as_bytes());
        for r in rows {
            for f in self.shape.fields {
                out.extend_from_slice(span(&r.element.bytes, f).unwrap_or_default());
            }
            for at in self.labels {
                out.extend_from_slice(
                    r.element
                        .texts
                        .get(at)
                        .map_or("", String::as_str)
                        .as_bytes(),
                );
                out.push(0);
            }
            for (l, rows) in self.nested.iter().zip(&r.nested) {
                l.say(rows, out);
            }
        }
    }
}

// ------------------------------------------------------------- the document

/// The encounters of a level document (module docs).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EncountersDoc {
    pub hash: String,
    /// The map's own characters.
    pub listed: u32,
    /// The ones after them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub characters: Vec<String>,
    /// The lists that changed, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lists: BTreeMap<String, ListDoc>,
}

/// One list that changed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListDoc {
    /// The map's own rows, counted.
    pub rows: u32,
    /// Every row, by id, when rows were added, removed or moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<String>,
    #[serde(default, rename = "row", skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<EntryDoc>,
}

/// One row that changed or is new.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntryDoc {
    pub id: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub set: BTreeMap<String, Val>,
    /// Bytes no field says, as hex by offset.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub raw: BTreeMap<String, String>,
    /// The lists in it that changed, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lists: BTreeMap<String, ListDoc>,
}

/// The AI triggers are in it when the document changes one (`triggers`), so
/// that one that does not is held to what it does say.
fn hash(e: &Encounters, triggers: bool) -> String {
    let mut bytes = Vec::new();
    let said = |l: &List| triggers || l.shape.name != TRIGGERS;
    for (l, rows) in lists().iter().zip(&e.lists).filter(|(l, _)| said(l)) {
        l.say(rows, &mut bytes);
    }
    short_hash(&bytes)
}

fn list_doc(
    list: &List,
    was: &[Row],
    now: &[Row],
    names: &Palettes<'_>,
) -> Result<Option<ListDoc>, String> {
    if was == now {
        return Ok(None);
    }
    let ids = |rows: &[Row]| rows.iter().map(|r| r.id).collect::<Vec<_>>();
    let order = (ids(was) != ids(now)).then(|| order_text(&ids(now)));
    let mut out = ListDoc {
        rows: was.len() as u32,
        order,
        changed: Vec::new(),
    };
    for row in now {
        let blank = list.blank(row.id);
        let base = match row.id {
            RowId::Source(n) => was
                .get(n as usize)
                .ok_or_else(|| format!("{} {n} is not a row of the map", list.shape.name))?,
            RowId::Added(_) => &blank,
        };
        if matches!(row.id, RowId::Source(_)) && base == row {
            continue;
        }
        let said = row_doc(&list.shape, row.id, &base.element, &row.element, names)?;
        let mut lists = BTreeMap::new();
        for (inner, (was, now)) in list.nested.iter().zip(base.nested.iter().zip(&row.nested)) {
            if let Some(doc) = list_doc(inner, was, now, names)? {
                lists.insert(inner.shape.name.to_owned(), doc);
            }
        }
        out.changed.push(EntryDoc {
            id: said.id,
            set: said.set,
            raw: said.raw,
            lists,
        });
    }
    Ok(Some(out))
}

/// The list `name` of `all`.
fn named<'a>(all: &'a [List], name: &str) -> Result<(usize, &'a List), String> {
    let at = all.iter().position(|l| l.shape.name == name);
    at.map(|i| (i, &all[i]))
        .ok_or_else(|| format!("{name:?} is not a list of the encounters"))
}

/// `was` with what `doc` says of it.
fn list_rows(
    list: &List,
    doc: &ListDoc,
    was: &[Row],
    names: &Palettes<'_>,
) -> Result<Vec<Row>, String> {
    let what = list.shape.name;
    if doc.rows != was.len() as u32 {
        return Err(format!(
            "the map has {} {what}, and the level was edited over {}",
            was.len(),
            doc.rows
        ));
    }
    let ids = match &doc.order {
        Some(order) => order_ids(order, doc.rows)?,
        None => (0..doc.rows).map(RowId::Source).collect(),
    };
    let own = (0..doc.rows).map(RowId::Source);
    if !list.moves && !ids.iter().copied().take(was.len()).eq(own) {
        return Err(format!(
            "the map's {what} keep their places, and the order moves one"
        ));
    }
    let mut said: BTreeMap<RowId, &EntryDoc> = BTreeMap::new();
    for r in &doc.changed {
        if said.insert(r.id.parse()?, r).is_some() {
            return Err(format!("{what} {} is listed twice", r.id));
        }
    }
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let mut row = match id {
            RowId::Source(n) => was[n as usize].clone(),
            RowId::Added(_) if said.contains_key(&id) => list.blank(id),
            RowId::Added(_) => {
                return Err(format!("{what} {id} is in the order and is not described"));
            }
        };
        if let Some(r) = said.remove(&id) {
            let line = RowDoc {
                id: r.id.clone(),
                like: None,
                set: r.set.clone(),
                raw: r.raw.clone(),
            };
            row.element = row_from(&list.shape, &line, &row.element, &[], names)?;
            for (name, doc) in &r.lists {
                let (i, inner) = named(&list.nested, name)?;
                row.nested[i] = list_rows(inner, doc, &row.nested[i], names)?;
            }
        }
        out.push(row);
    }
    match said.keys().next() {
        Some(id) => Err(format!("{what} {id} is described and is not in the order")),
        None => Ok(out),
    }
}

/// Whether the names and the ids of `doc` are ones the encounters have.
fn check_words(all: &[List], docs: &BTreeMap<String, ListDoc>) -> Result<(), String> {
    for (name, doc) in docs {
        let (_, list) = named(all, name)?;
        if let Some(order) = &doc.order {
            order_ids(order, doc.rows)?;
        }
        for r in &doc.changed {
            let id: RowId = r.id.parse()?;
            let shape = &list.shape;
            let known = |n: &String| {
                shape.fields.iter().any(|f| key(f) == *n) || shape.texts.iter().any(|(_, t)| t == n)
            };
            if let Some(n) = r.set.keys().find(|n| !known(n)) {
                return Err(format!("{name} {id}: it has no {n:?}"));
            }
            check_words(&list.nested, &r.lists)?;
        }
    }
    Ok(())
}

impl EncountersDoc {
    /// What of `source`, the map's own, `now` changed; `None` when it
    /// changed nothing. It is read back before it is given out, as
    /// [`LevelDoc::of`] does.
    pub fn of(
        source: &Encounters,
        now: &Encounters,
        palettes: Palettes<'_>,
    ) -> Result<Option<Self>, String> {
        if source == now {
            return Ok(None);
        }
        let more = now
            .characters
            .strip_prefix(source.characters.as_slice())
            .ok_or("the map's own characters changed, and the squads name them by their places")?;
        let characters = more
            .iter()
            .map(|c| c.clone().ok_or("a new character has no tag"));
        let mut doc = Self {
            hash: String::new(),
            listed: source.characters.len() as u32,
            characters: characters.collect::<Result<_, _>>()?,
            lists: BTreeMap::new(),
        };
        let names = Palettes {
            characters: &now.characters,
            ..palettes
        };
        for (l, (was, now)) in lists().iter().zip(source.lists.iter().zip(&now.lists)) {
            if let Some(list) = list_doc(l, was, now, &names)? {
                doc.lists.insert(l.shape.name.to_owned(), list);
            }
        }
        doc.hash = hash(source, doc.lists.contains_key(TRIGGERS));
        if doc.apply(source, palettes)? != *now {
            return Err(
                "the level document does not read back to the encounters: it is not saved".into(),
            );
        }
        Ok(Some(doc))
    }

    /// Whether it was made over `source`, the map's own.
    pub fn check_source(&self, source: &Encounters) -> Result<(), String> {
        if hash(source, self.lists.contains_key(TRIGGERS)) != self.hash {
            return Err("the map's encounters are not the ones the level was edited over".into());
        }
        Ok(())
    }

    /// `source` with its changes. The palettes are the level's as the
    /// document leaves it; the characters are its own.
    pub fn apply(&self, source: &Encounters, palettes: Palettes<'_>) -> Result<Encounters, String> {
        if self.listed != source.characters.len() as u32 {
            return Err("the map's characters are not the ones the level was edited over".into());
        }
        let mut out = source.clone();
        out.characters
            .extend(self.characters.iter().cloned().map(Some));
        let characters = out.characters.clone();
        let names = Palettes {
            characters: &characters,
            ..palettes
        };
        for (name, doc) in &self.lists {
            let (i, list) = named(lists(), name)?;
            out.lists[i] = list_rows(list, doc, &source.lists[i], &names)?;
        }
        Ok(out)
    }

    pub(super) fn check(&self) -> Result<(), String> {
        check_words(lists(), &self.lists)
    }
}

#[cfg(test)]
#[path = "encounters_tests.rs"]
mod tests;
