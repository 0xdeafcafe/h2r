//! The encounters of a level document ([`content::level_doc::encounters`]):
//! the scenario's squads, zones and orders in the document's form, and the
//! ones a document says put into a map as it opens.
use content::level_doc::encounters::{EncountersDoc, List, Palettes, Row, lists};
use content::level_doc::{self, RowId};
use tags::bytes::{i16_at, put_u32, u16_at};

use super::*;
use crate::encounters::{AreaRef, Encounters, Order, Squad, Trigger, Zone};

fn declined(why: impl Into<String>) -> Error {
    Error::Declined(why.into())
}

/// A row as this map has it: its bytes, and the lists in it.
#[derive(Clone, Default)]
struct Raw {
    bytes: Vec<u8>,
    nested: Vec<Vec<Raw>>,
}

fn plain(rows: &[Vec<u8>]) -> Vec<Raw> {
    let raw = |bytes: &Vec<u8>| Raw {
        bytes: bytes.clone(),
        nested: Vec::new(),
    };
    rows.iter().map(raw).collect()
}

fn bytes(rows: Vec<Raw>) -> Vec<Vec<u8>> {
    rows.into_iter().map(|r| r.bytes).collect()
}

/// The blocks in [`lists`]' order.
fn raws(e: &Encounters) -> [Vec<Raw>; 5] {
    let areas = |set: &[AreaRef]| plain(&set.iter().map(AreaRef::bytes).collect::<Vec<_>>());
    let squad = |s: &Squad| Raw {
        bytes: s.raw.clone(),
        nested: vec![plain(&s.starts)],
    };
    let zone = |z: &Zone| Raw {
        bytes: z.raw.clone(),
        nested: vec![plain(&z.positions), plain(&z.areas)],
    };
    let order = |o: &Order| Raw {
        bytes: o.raw.clone(),
        nested: vec![areas(&o.primary), areas(&o.secondary)],
    };
    let trigger = |t: &Trigger| Raw {
        bytes: t.raw.clone(),
        nested: vec![plain(&t.conditions)],
    };
    [
        plain(&e.groups),
        e.squads.iter().map(squad).collect(),
        e.zones.iter().map(zone).collect(),
        e.orders.iter().map(order).collect(),
        e.triggers.iter().map(trigger).collect(),
    ]
}

fn encounters(
    characters: Vec<TagRef>,
    [groups, squads, zones, orders, triggers]: [Vec<Raw>; 5],
) -> Encounters {
    let areas = |set: Vec<Raw>| {
        let area = |r: Raw| AreaRef {
            kind: u16_at(&r.bytes, 0),
            zone: i16_at(&r.bytes, 4),
            area: i16_at(&r.bytes, 6),
        };
        set.into_iter().map(area).collect::<Vec<_>>()
    };
    let squad = |mut r: Raw| Squad {
        starts: bytes(std::mem::take(&mut r.nested[0])),
        raw: r.bytes,
    };
    let zone = |mut r: Raw| Zone {
        positions: bytes(std::mem::take(&mut r.nested[0])),
        areas: bytes(std::mem::take(&mut r.nested[1])),
        raw: r.bytes,
    };
    let order = |mut r: Raw| Order {
        primary: areas(std::mem::take(&mut r.nested[0])),
        secondary: areas(std::mem::take(&mut r.nested[1])),
        raw: r.bytes,
    };
    let trigger = |mut r: Raw| Trigger {
        conditions: bytes(std::mem::take(&mut r.nested[0])),
        raw: r.bytes,
    };
    Encounters {
        characters,
        groups: bytes(groups),
        squads: squads.into_iter().map(squad).collect(),
        zones: zones.into_iter().map(zone).collect(),
        orders: orders.into_iter().map(order).collect(),
        triggers: triggers.into_iter().map(trigger).collect(),
    }
}

impl Scenario {
    /// The tags the weapon and the vehicle palette list, for the squads
    /// that name one by its place.
    fn encounter_palettes(&self) -> [Vec<Option<String>>; 2] {
        [BlockKind::Weapons, BlockKind::Vehicles].map(|kind| {
            self.block(kind)
                .palette
                .iter()
                .map(|t| self.tag_text(*t))
                .collect()
        })
    }

    /// `now` as the document has it; `was` is the map's own.
    fn encounter_rows(&self, list: &List, now: &[Raw], was: &[Raw]) -> Result<Vec<Row>> {
        let element = |r: &Raw| {
            let text = |at: u32| {
                self.string_text(u32_at(&r.bytes, at as usize))
                    .map(str::to_owned)
            };
            list.element(&r.bytes, &text)
        };
        let elements: Vec<_> = now.iter().map(element).collect();
        let ids = list.ids(&elements, &was.iter().map(element).collect::<Vec<_>>());
        let mut out = Vec::with_capacity(now.len());
        for ((id, element), raw) in ids.into_iter().zip(elements).zip(now) {
            let own = match id {
                RowId::Source(n) => Some(&was[n as usize]),
                RowId::Added(_) => None,
            };
            let unread =
                |at: &u32| !element.texts.contains_key(at) && u32_at(&raw.bytes, *at as usize) != 0;
            if own.is_none() && list.strings().any(|at| unread(&at)) {
                return Err(declined(format!(
                    "{} {id} has a name the map's strings do not have",
                    list.shape.name
                )));
            }
            let mut nested = Vec::with_capacity(list.nested.len());
            for (i, inner) in list.nested.iter().enumerate() {
                let was = own.map_or(&[][..], |r| &r.nested[i]);
                nested.push(self.encounter_rows(inner, &raw.nested[i], was)?);
            }
            out.push(Row {
                id,
                element,
                nested,
            });
        }
        Ok(out)
    }

    fn encounters_as(&self, now: &Encounters) -> Result<level_doc::encounters::Encounters> {
        let characters = now.characters.iter().map(|t| self.tag_text(*t)).collect();
        let (was, now) = (raws(&self.encounters.source), raws(now));
        let rows = lists().iter().zip(now.iter().zip(&was));
        Ok(level_doc::encounters::Encounters {
            characters,
            lists: rows
                .map(|(l, (now, was))| self.encounter_rows(l, now, was))
                .collect::<Result<_>>()?,
        })
    }

    /// What a level document says of the encounters: nothing when they are
    /// the map's own.
    pub(super) fn encounters_doc(&self) -> Result<Option<EncountersDoc>> {
        if self.encounters.error.is_some() || !self.encounters.is_modified() {
            return Ok(None);
        }
        let source = self.encounters_as(&self.encounters.source)?;
        let now = self.encounters_as(&self.encounters.now)?;
        let [weapons, vehicles] = &self.encounter_palettes();
        EncountersDoc::of(
            &source,
            &now,
            Palettes {
                characters: &[],
                weapons,
                vehicles,
            },
        )
        .map_err(declined)
    }

    /// The bytes of `rows` in this map. `source` is the map's own, as the
    /// document has them and as they are: what of a row the document left
    /// alone keeps the map's bytes.
    fn encounter_raws(
        &self,
        list: &List,
        rows: &[Row],
        source: (&[Row], &[Raw]),
    ) -> Result<Vec<Raw>> {
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let own = match row.id {
                RowId::Source(n) => Some((&source.0[n as usize], &source.1[n as usize])),
                RowId::Added(_) => None,
            };
            let mut bytes = list.bytes(&row.element).map_err(declined)?;
            for at in list.strings() {
                let Some(text) = row.element.texts.get(&at) else {
                    continue;
                };
                let id = match own {
                    Some((was, raw)) if was.element.texts.get(&at) == Some(text) => {
                        u32_at(&raw.bytes, at as usize)
                    }
                    _ => self.known_string(text)?,
                };
                put_u32(&mut bytes, at as usize, id);
            }
            if let Some((_, raw)) = own {
                for at in list.pairs().map(|at| at as usize) {
                    bytes[at..at + 8].copy_from_slice(&raw.bytes[at..at + 8]);
                }
            }
            let mut nested = Vec::with_capacity(list.nested.len());
            for (i, inner) in list.nested.iter().enumerate() {
                let was = own.map_or((&[][..], &[][..]), |(row, raw)| {
                    (&row.nested[i][..], &raw.nested[i][..])
                });
                nested.push(self.encounter_raws(inner, &row.nested[i], was)?);
            }
            out.push(Raw { bytes, nested });
        }
        Ok(out)
    }

    /// Make the encounters what `doc` says, over a map whose own they still
    /// are and whose palettes are the document's already.
    pub(super) fn take_encounters(
        &mut self,
        doc: &EncountersDoc,
        find: &dyn Fn(&str) -> Result<TagRef>,
    ) -> Result<()> {
        if let Some(why) = &self.encounters.error {
            return Err(declined(format!("the map's encounters do not read: {why}")));
        }
        let source = self.encounters_as(&self.encounters.source)?;
        doc.check_source(&source).map_err(declined)?;
        let [weapons, vehicles] = &self.encounter_palettes();
        let now = doc
            .apply(
                &source,
                Palettes {
                    characters: &[],
                    weapons,
                    vehicles,
                },
            )
            .map_err(declined)?;
        let mut characters = self.encounters.source.characters.clone();
        for tag in &doc.characters {
            characters.push(find(tag)?);
        }
        let was = raws(&self.encounters.source);
        let mut blocks: [Vec<Raw>; 5] = Default::default();
        for (i, list) in lists().iter().enumerate() {
            blocks[i] = self.encounter_raws(list, &now.lists[i], (&source.lists[i], &was[i]))?;
        }
        let next = encounters(characters, blocks);
        self.encounters.check(&next)?;
        self.set_encounters(next)?;
        if let Some(strings) = &self.strings {
            self.encounters.resolve_names(strings);
        }
        Ok(())
    }
}
