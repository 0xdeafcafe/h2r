//! A vehicle's own prompt text in the HUD's string list (`vehicle.prompts`,
//! docs/dev/cross-game-data.md; docs/games/h1/asset-store.md).
//!
//! The HUD finds a seat's entry prompt (`vehi seats[].enter_seat_string`)
//! and the flip prompt (`vehi +0x21c`) by string id in the HUD globals'
//! string list (`hudg +0x3f8`, a `unic`), which is Halo 2's in every image.
//! A prompt name that no vehicle of a Halo 2-model sandbox names is not in
//! that list:
//!
//! | The name | The field | The HUD's list |
//! |---|---|---|
//! | a Halo 2 vehicle's | as it is | holds it |
//! | another's, its text in a stored string list of the vehicle's prefix (a `unic` whose payload carries rows, `tag_writers::locales::rows_of`) | `<prefix><name>` | gains the row `<prefix><name>` with that text ([`SandboxSource::prompt_list`]) |
//! | another's, its text in no such list | the Halo 2 role donor's when the ladder fills the facet, else its own | unchanged; a [`PromptGap`] in [`super::Applied::prompt_gaps`] |
//!
//! The carried row's name starts with the vehicle's sandbox prefix, so it
//! cannot meet a Halo 2 name with other text, nor another game's.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use map::FourCC;
use tags::defs::{Record, Str, Val};
use tags::repo::{Body, LooseTag, Origin, RawRes, Result, TagKey, TagSource};

use super::{SandboxSource, VEHICLE_FLIP, VEHICLE_SEATS, SEAT_PROMPT, sheets};
use crate::sandbox::{Game, Row};

const UNIC: FourCC = FourCC(*b"unic");
const VEHI: FourCC = FourCC(*b"vehi");
/// `hudg +0x3f8`: the HUD's string list (`hud_strings`).
const HUD_STRINGS: usize = 0x3f8;
const FACET: &str = "vehicle.prompts";

/// A vehicle prompt whose text the build finds in no string list: the HUD
/// shows the Halo 2 role donor's prompt, or none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptGap {
    pub vehicle: TagKey,
    /// The string id name the vehicle's field holds.
    pub name: String,
    pub why: String,
}

impl std::fmt::Display for PromptGap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: vehicle.prompts: prompt {:?} {}", self.vehicle, self.name, self.why)
    }
}

/// What the build does to the vehicles' prompts and the HUD's list.
#[derive(Debug, Default)]
pub(super) struct Plan {
    /// The HUD's string list.
    list: Option<TagKey>,
    /// By vehicle, each carried name: its own to the list's.
    renames: HashMap<TagKey, BTreeMap<String, String>>,
    /// The rows the list gains: name and text.
    rows: BTreeMap<String, String>,
}

/// The string id names of a vehicle's flip prompt and seat entry prompts.
fn prompt_names(rec: &Record) -> Vec<String> {
    let mut out = Vec::new();
    let mut take = |v: Option<&Val>| {
        if let Some(Val::String(Str::Text(n))) = v
            && !n.is_empty()
        {
            out.push(n.clone());
        }
    };
    take(rec.at(VEHICLE_FLIP));
    if let Some(Val::Block(seats)) = rec.at(VEHICLE_SEATS) {
        for s in seats {
            take(s.at(SEAT_PROMPT));
        }
    }
    out
}

/// The value a prompt field takes: the carried name of its own, else
/// `donor` (`true`: the donor's).
pub(super) fn pick(carried: &BTreeMap<String, String>, own: Option<&Val>, donor: Option<&Val>) -> (Option<Val>, bool) {
    if let Some(Val::String(Str::Text(n))) = own
        && let Some(to) = carried.get(n)
    {
        return (Some(Val::String(Str::Text(to.clone()))), false);
    }
    (donor.cloned(), true)
}

impl<S: TagSource> SandboxSource<S> {
    /// The HUD's string list: the HUD globals' `hud_strings`.
    fn hud_list(&mut self) -> Result<Option<TagKey>> {
        let Some(hudg) = self.hud_globals()? else { return Ok(None) };
        Ok(match self.inner.read(&hudg)? {
            Some(LooseTag { body: Body::Tree(t), .. }) => t
                .nodes
                .first()
                .and_then(|n| sheets::ref_at(n, HUD_STRINGS))
                .filter(|k| k.group == UNIC),
            _ => None,
        })
    }

    /// The longest sandbox prefix `key` is under; `None` for Halo 2's own.
    fn own_prefix(&self, key: &TagKey) -> Option<String> {
        self.resolved
            .sources()
            .map(|s| s.prefix.as_str())
            .filter(|p| !p.is_empty() && key.path.starts_with(p))
            .max_by_key(|p| p.len())
            .map(str::to_owned)
    }

    /// The prompt names the HUD's list holds: those the vehicles of the
    /// Halo 2-model sandboxes name (Halo 2's own tags).
    fn held_prompt_names(&mut self) -> Result<BTreeSet<String>> {
        let mut keys: Vec<TagKey> = self
            .resolved
            .sources()
            .filter(|s| s.hud == Game::Halo2)
            .flat_map(|s| s.roles.values())
            .filter_map(|row| match row {
                Row::Tag(p) if p.key.group == VEHI => Some(p.key.clone()),
                _ => None,
            })
            .filter(|k| self.own_prefix(k).is_none())
            .collect();
        keys.sort();
        keys.dedup();
        let mut out = BTreeSet::new();
        for k in keys {
            let Some(tag) = self.inner.read(&k)? else { continue };
            if let Body::Tree(_) = &tag.body {
                out.extend(prompt_names(&self.rec_of(&tag)?));
            }
        }
        Ok(out)
    }

    /// Every row of the stored string lists under `prefix` that carry rows,
    /// by name; the first list in key order wins a name.
    fn stored_rows(&mut self, prefix: &str) -> Result<HashMap<String, String>> {
        if self.held.is_none() {
            self.held = Some(self.inner.keys().into_iter().collect());
        }
        let mut lists: Vec<TagKey> = self
            .held
            .as_ref()
            .expect("read above")
            .iter()
            .filter(|k| k.group == UNIC && k.path.starts_with(prefix))
            .cloned()
            .collect();
        lists.sort();
        let mut out = HashMap::new();
        for k in lists {
            let Some(tag) = self.inner.read(&k)? else { continue };
            let Some(res) = level_store::payload_of(&tag).cloned() else { continue };
            let bytes = self.inner.raw(&res).map_err(|e| self.fail(&k, format!("its rows: {e}")))?;
            for (name, text) in tag_writers::locales::rows_of(&bytes).unwrap_or_default() {
                out.entry(name).or_insert(text);
            }
        }
        Ok(out)
    }

    /// Plans every ladder vehicle's prompts once (module docs); each gap is
    /// logged and listed in [`super::Applied::prompt_gaps`].
    fn plan_prompts(&mut self) -> Result<&Plan> {
        if self.prompt_plan.is_none() {
            let plan = self.make_prompt_plan()?;
            self.prompt_plan = Some(plan);
        }
        Ok(self.prompt_plan.as_ref().expect("set above"))
    }

    fn make_prompt_plan(&mut self) -> Result<Plan> {
        let mut vehicles: Vec<TagKey> =
            self.steps.iter().filter(|s| s.facet == FACET).map(|s| s.object.clone()).collect();
        vehicles.sort();
        vehicles.dedup();
        let mut plan = Plan { list: self.hud_list()?, ..Plan::default() };
        if vehicles.is_empty() {
            return Ok(plan);
        }
        let held = self.held_prompt_names()?;
        let mut texts: HashMap<String, HashMap<String, String>> = HashMap::new();
        let mut gaps = Vec::new();
        for v in vehicles {
            let Some(tag) = self.inner.read(&v)? else { continue };
            let Body::Tree(_) = &tag.body else { continue };
            let foreign: BTreeSet<String> =
                prompt_names(&self.rec_of(&tag)?).into_iter().filter(|n| !held.contains(n)).collect();
            if foreign.is_empty() {
                continue;
            }
            // A Halo 2 tag's names are Halo 2's own list's.
            let Some(prefix) = self.own_prefix(&v) else { continue };
            if !texts.contains_key(&prefix) {
                let rows = self.stored_rows(&prefix)?;
                texts.insert(prefix.clone(), rows);
            }
            let rows = &texts[&prefix];
            let mut renames = BTreeMap::new();
            for name in foreign {
                let why = match (&plan.list, rows.get(&name)) {
                    (Some(_), Some(text)) => {
                        let carried =
                            if name.starts_with(&prefix) { name.clone() } else { format!("{prefix}{name}") };
                        plan.rows.insert(carried.clone(), text.clone());
                        renames.insert(name, carried);
                        continue;
                    }
                    (None, _) => "has no string list to go in: the level's HUD globals name none".to_owned(),
                    (Some(_), None) => format!("is in no stored string list under {prefix}"),
                };
                gaps.push(PromptGap { vehicle: v.clone(), name, why });
            }
            if !renames.is_empty() {
                plan.renames.insert(v, renames);
            }
        }
        for g in &gaps {
            logging::log_once!(warn, target: "sandbox", "sandbox {}: {g}; the HUD shows its Halo 2 role's prompt, or none", self.target);
        }
        self.applied.prompt_gaps.extend(gaps);
        self.applied.carried_prompts = plan.rows.len();
        Ok(plan)
    }

    /// The names of `vehicle`'s prompts carried into the HUD's list: its
    /// own to the list's.
    pub(super) fn carried_prompts(&mut self, vehicle: &TagKey) -> Result<BTreeMap<String, String>> {
        Ok(self.plan_prompts()?.renames.get(vehicle).cloned().unwrap_or_default())
    }

    /// Whether `key` is a vehicle whose prompts the HUD's list carries.
    pub(super) fn carries_prompts(&mut self, key: &TagKey) -> Result<bool> {
        Ok(key.group == VEHI && self.plan_prompts()?.renames.contains_key(key))
    }

    /// Whether `key` is the HUD's string list and gains rows.
    pub(super) fn is_prompt_list(&mut self, key: &TagKey) -> Result<bool> {
        if key.group != UNIC {
            return Ok(false);
        }
        let plan = self.plan_prompts()?;
        Ok(plan.list.as_ref() == Some(key) && !plan.rows.is_empty())
    }

    /// The HUD's string list with the carried rows as a payload of its own
    /// (`tag_writers::locales::appended_payload`), which the build places
    /// after the rows of its English range (`level_sandbox::settle`).
    pub(super) fn prompt_list(&mut self, mut tag: LooseTag) -> Result<LooseTag> {
        let rows: Vec<(String, String)> =
            self.plan_prompts()?.rows.iter().map(|(n, t)| (n.clone(), t.clone())).collect();
        let key = tag.key.clone();
        let Body::Tree(tree) = &mut tag.body else {
            return Err(self.fail(&key, "the HUD's string list is an alias: it cannot take the vehicles' prompts"));
        };
        let payload = tag_writers::locales::appended_payload(&rows);
        let res = RawRes { origin: Origin::Local, len: payload.len() as u32, hash: tags::repo::sha256(&payload) };
        tree.raws.push(res.clone());
        self.prompt_payloads.insert(res.hash, payload);
        Ok(tag)
    }

    /// A vehicle the ladder does not fill: its carried prompts renamed.
    pub(super) fn own_prompts(&mut self, tag: LooseTag) -> Result<LooseTag> {
        Ok(self.write_prompts(tag, None)?.0)
    }

    /// Writes each prompt field of `tag`: its carried name ([`pick`]), else
    /// the donor's paired value. Whether it changed the tag, and whether it
    /// took any of the donor's.
    pub(super) fn write_prompts(&mut self, tag: LooseTag, donor: Option<&Record>) -> Result<(LooseTag, bool, bool)> {
        let key = tag.key.clone();
        let carried = self.carried_prompts(&key)?;
        let mut rec = self.rec_of(&tag)?;
        let (mut wrote, mut took) = (false, false);
        let mut fields: Vec<(String, Option<Val>)> = Vec::new();
        let (value, from_donor) = pick(&carried, rec.at(VEHICLE_FLIP), donor.and_then(|d| d.at(VEHICLE_FLIP)));
        fields.push((VEHICLE_FLIP.to_owned(), value));
        let mut donated = vec![from_donor];
        let donor_seats: &[Record] = match donor.and_then(|d| d.at(VEHICLE_SEATS)) {
            Some(Val::Block(b)) => b,
            _ => &[],
        };
        let (kinds, own_seats): (Vec<super::SeatKind>, Vec<Option<Val>>) = match rec.at(VEHICLE_SEATS) {
            Some(Val::Block(b)) => b.iter().map(|s| (super::seat_kind(s), s.at(SEAT_PROMPT).cloned())).unzip(),
            _ => (Vec::new(), Vec::new()),
        };
        for (i, own) in own_seats.iter().enumerate() {
            let theirs = super::paired_seat(donor_seats, &kinds, i).and_then(|s| s.at(SEAT_PROMPT));
            let (value, from_donor) = pick(&carried, own.as_ref(), theirs);
            fields.push((format!("{VEHICLE_SEATS}[{i}].{SEAT_PROMPT}"), value));
            donated.push(from_donor);
        }
        for ((path, value), from_donor) in fields.into_iter().zip(donated) {
            let Some(value) = value else { continue };
            if rec.at(&path) != Some(&value) {
                rec.set(&path, value).map_err(|e| self.fail(&key, format!("{path}: {e}")))?;
                wrote = true;
                took |= from_donor;
            }
        }
        if !wrote {
            return Ok((tag, false, false));
        }
        Ok((self.tag_of(&key, &tag, &rec)?, true, took))
    }
}
