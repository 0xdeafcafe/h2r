//! The Forge map variants of playlist entries
//! (docs/live/live-server/admin/live-admin.md, "Map variants on entries";
//! docs/extensions/forge/forge-map-variants-files.md, "How a pick names a map
//! variant").
//!
//! The hopper file has no room for a `MapId`, so an entry's map variant is
//! a row of a table kept beside it: the wire types and the event are
//! `live_proto::hopper::map_variants`. [`crate::admin::put_hopper`] writes
//! the file and its table in one append, moving each row with its record
//! ([`patched`]); [`put_map_variants`] sets the table of a file published
//! whole. A table names its file by hash and says nothing about another.
//!
//! An entry's map variant is allowed in its hopper's ranked sessions as a
//! pinned map is ([`Live::hopper_plays`]), and `GET /v1/hoppers/pins`
//! serves it beside the pins, so taking it off the entry takes it off the
//! list.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, RwLock};

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::put;
use axum::Router;
use live_proto::hopper::map_variants::{
    self as wire, EntryVariant, HOPPER_VARIANTS_SET, HopperVariant, Table, VariantsDoc, VariantsSet,
};
use live_proto::hopper::{
    HALO_2_HOPPER_FILE, HOPPERS, HopperFile, MAX_RECORDS, RECORD, VARIANT_AT, defaults,
};
use live_proto::maps::MapId;
use live_proto::{ErrorCode, HALO_2_TITLE_ID, TitleId, lxm};

use crate::admin::{HoppersPatch, hopper_error, require_admin};
use crate::app::{ApiError, Live, invalid};
use crate::dispatch::Subscriber;
use crate::http::{bearer, body_bytes};
use crate::store::{NewEvent, RecordedEvent};

type ApiResult<T> = Result<T, ApiError>;

// ---------- the projection ----------

/// Each title's newest table, with the hash of the file it goes with.
#[derive(Default)]
pub struct HopperVariants {
    state: RwLock<HashMap<TitleId, (String, Table)>>,
}

impl Subscriber for HopperVariants {
    fn name(&self) -> &str {
        "hopper-variants"
    }

    fn apply(&self, event: &RecordedEvent) {
        if event.body.kind != HOPPER_VARIANTS_SET {
            return;
        }
        let Ok(set) = serde_json::from_value::<VariantsSet>(event.body.data.clone()) else {
            return;
        };
        let Ok(table) = wire::table(&set.entries) else {
            return;
        };
        self.state
            .write()
            .unwrap()
            .insert(set.title_id, (set.file, table));
    }
}

// ---------- pure parts ----------

/// The table after `patch`, whose records' `from` name positions in the
/// file as it stood: a record that says nothing of its map variant carries
/// its source's, `null` drops it and an id sets it. An entry built afresh
/// from a built-in game variant has no source, so it has none unless it
/// names one.
pub fn patched(before: &Table, patch: &HoppersPatch) -> Table {
    let mut out = before.clone();
    for h in &patch.hoppers {
        if h.clear {
            out.retain(|&(hopper, _), _| hopper != h.index);
            continue;
        }
        let Some(records) = &h.records else {
            if let Some(count) = h.record_count {
                out.retain(|&(hopper, entry), _| hopper != h.index || entry < count as usize);
            }
            continue;
        };
        out.retain(|&(hopper, _), _| hopper != h.index);
        for (j, r) in records.iter().enumerate() {
            let picked = match r.map_variant {
                Some(picked) => picked,
                None if r.variant.is_some() => None,
                None => before
                    .get(&(r.from_hopper.unwrap_or(h.index), r.from.unwrap_or(j)))
                    .copied(),
            };
            if let Some(id) = picked {
                out.insert((h.index, j), id);
            }
        }
    }
    out
}

/// Whether each entry of `hoppers` may play the map variant `table` gives
/// it: one published and listed here, of the entry's own map. Two entries of
/// one playlist with the same map and game variant must name the same map
/// variant, so a host can tell which was drawn from the map and game
/// variant it was handed.
pub fn check(
    file: &HopperFile,
    hoppers: &[usize],
    table: &Table,
    find: impl Fn(&MapId) -> EntryVariant,
) -> ApiResult<()> {
    for &i in hoppers {
        let count = (file.hopper(i).map_err(hopper_error)?.record_count as usize).min(MAX_RECORDS);
        if let Some((_, entry)) = table.keys().find(|&&(h, entry)| h == i && entry >= count) {
            return Err(invalid(format!(
                "playlist {} has no entry {} to give a map variant",
                i + 1,
                entry + 1
            )));
        }
        let mut drawn: BTreeMap<Vec<u8>, (usize, Option<MapId>)> = BTreeMap::new();
        for j in 0..count {
            let picked = table.get(&(i, j)).copied();
            let level = file.record(i, j).map_err(hopper_error)?.id;
            if let Some(id) = picked {
                let at = format!("playlist {} entry {}", i + 1, j + 1);
                let v = find(&id);
                if v.id.is_empty() {
                    return Err(invalid(format!("{at}: no map variant {id} is published here")));
                }
                if !v.available {
                    return Err(invalid(format!(
                        "{at}: {} is not listed on Live: publish it first",
                        v.name
                    )));
                }
                let map = defaults::map_file(level);
                if !map.is_some_and(|m| m.eq_ignore_ascii_case(&v.base_map)) {
                    return Err(invalid(format!(
                        "{at}: {} is a variant of {}, and the entry's map is {}",
                        v.name,
                        v.base_map,
                        map.map_or_else(|| level.to_string(), str::to_owned)
                    )));
                }
            }
            let slot = file.slot(i, j).map_err(hopper_error)?;
            let mut key = level.to_le_bytes().to_vec();
            key.extend_from_slice(&slot[VARIANT_AT..RECORD]);
            match drawn.get(&key) {
                Some(&(first, other)) if other != picked => {
                    return Err(invalid(format!(
                        "playlist {} entries {} and {} have the same map and game variant, so \
                         they must have the same map variant",
                        i + 1,
                        first + 1,
                        j + 1
                    )));
                }
                Some(_) => {}
                None => {
                    drawn.insert(key, (j, picked));
                }
            }
        }
    }
    Ok(())
}

// ---------- the service ----------

impl Live {
    /// The hash of the hopper file served for `title`.
    fn hopper_file_hash(&self, title: TitleId) -> Option<String> {
        let published = self
            .model
            .read()
            .files
            .get(&(title, HALO_2_HOPPER_FILE.to_owned()))
            .map(|f| f.meta.sha256.clone());
        published.or_else(|| {
            (title == HALO_2_TITLE_ID).then(|| crate::default_hopper::file().0.sha256.clone())
        })
    }

    /// The map variants of `title`'s hopper file `file` (its hash).
    pub(crate) fn entry_variants(&self, title: TitleId, file: &str) -> Table {
        self.hopper_variants
            .state
            .read()
            .unwrap()
            .get(&title)
            .filter(|(of, _)| of == file)
            .map(|(_, table)| table.clone())
            .unwrap_or_default()
    }

    /// What `id` names, for an entry that has it.
    pub(crate) fn entry_variant(&self, id: &MapId) -> EntryVariant {
        match self.map_variant_of(id) {
            Some(v) => EntryVariant {
                map_id: *id,
                id: v.id,
                name: v.name,
                base_map: v.base_map,
                available: !v.unlisted,
            },
            None => EntryVariant {
                map_id: *id,
                id: String::new(),
                name: String::new(),
                base_map: String::new(),
                available: false,
            },
        }
    }

    /// Whether an entry of Halo 2's hopper `hopper` plays the map `id`, a
    /// variant still listed.
    pub(crate) fn hopper_plays(&self, hopper: u32, id: &MapId) -> bool {
        let Some(file) = self.hopper_file_hash(HALO_2_TITLE_ID) else {
            return false;
        };
        let named = self
            .entry_variants(HALO_2_TITLE_ID, &file)
            .iter()
            .any(|(&(h, _), v)| h == hopper as usize && v == id);
        named && self.entry_variant(id).available
    }

    /// Every entry of Halo 2's served file with a map variant that can be
    /// played, for `GET /v1/hoppers/pins`.
    pub(crate) async fn playable_variants(&self) -> Vec<HopperVariant> {
        let Some(hash) = self.hopper_file_hash(HALO_2_TITLE_ID) else {
            return Vec::new();
        };
        let table = self.entry_variants(HALO_2_TITLE_ID, &hash);
        if table.is_empty() {
            return Vec::new();
        }
        let Some(file) = self.hoppers().await else {
            return Vec::new();
        };
        table
            .iter()
            .filter_map(|(&(hopper, entry), id)| {
                let variant = self.entry_variant(id);
                let map = file.record(hopper, entry).ok()?.id;
                variant.available.then_some(HopperVariant {
                    hopper_id: hopper as u32,
                    entry: entry as u32,
                    map,
                    record: wire::record_hash(file.slot(hopper, entry).ok()?),
                    variant,
                })
            })
            .collect()
    }

    /// The event that makes `table` the map variants of `title`'s file
    /// `file`; none when there is none to write and none to take away.
    pub(crate) fn variants_event(&self, title: TitleId, file: &str, table: &Table) -> Option<NewEvent> {
        let known = self.hopper_variants.state.read().unwrap().contains_key(&title);
        if table.is_empty() && !known {
            return None;
        }
        let set = VariantsSet {
            title_id: title,
            file: file.to_owned(),
            entries: wire::rows(table),
        };
        Some(self.server_event(
            wire::stream(title),
            HOPPER_VARIANTS_SET,
            serde_json::to_value(set).expect("serializes"),
        ))
    }
}

// ---------- the route ----------

/// `PUT /v1/titles/{title}/hopper/map-variants`: admin-only. The whole
/// table of a file published whole (`h2 live hopper import`), which names
/// the file by hash: another file than the one served now is refused.
async fn put_map_variants(
    State(live): State<Arc<Live>>,
    headers: HeaderMap,
    Path(title): Path<String>,
    body: Result<Bytes, BytesRejection>,
) -> ApiResult<Response> {
    let title = TitleId::parse(&title).map_err(|_| invalid("title ids are 8 hex digits"))?;
    let author = live.authenticate(bearer(&headers), lxm::TITLES_WRITE)?;
    require_admin(&live, &author)?;
    live.rate_limit(&author, lxm::TITLES_WRITE)?;
    let bytes = body_bytes(body)?;
    let doc: VariantsDoc =
        serde_json::from_slice(&bytes).map_err(|e| invalid(format!("map variants: {e}")))?;
    let (meta, bytes) = live.file(title, HALO_2_HOPPER_FILE).await?;
    if meta.sha256 != doc.file {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "the map variants are for another hopper file than the one published",
        ));
    }
    let file = HopperFile::parse_legacy(&bytes)
        .map_err(|e| invalid(format!("the published hopper file does not parse ({e})")))?;
    let table = wire::table(&doc.entries).map_err(invalid)?;
    if let Some((h, _)) = table.keys().find(|(h, _)| *h >= HOPPERS) {
        return Err(invalid(format!("hopper index {h} is out of range (there are 16)")));
    }
    let used: Vec<usize> = (0..HOPPERS)
        .filter(|i| table.keys().any(|(h, _)| h == i))
        .collect();
    check(&file, &used, &table, |id| live.entry_variant(id))?;
    if let Some(event) = live.variants_event(title, &meta.sha256, &table) {
        let recorded = live.store().append(vec![event], &[]).await?;
        live.wait_applied(recorded[0].position).await?;
    }
    Ok(crate::http::json(
        StatusCode::OK,
        &serde_json::json!({"entries": doc.entries, "position": live.position()}),
    ))
}

/// The route, apart from the file's own (`http.rs`).
pub(crate) fn routes() -> Router<Arc<Live>> {
    Router::new().route(
        "/v1/titles/{title}/hopper/map-variants",
        put(put_map_variants),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use live_proto::hopper::variant::{GameType, VariantRecord};
    use live_proto::hopper::{Entry, Hopper, set_slot_entry};
    use serde_json::json;

    fn id(n: u8) -> MapId {
        MapId([n; 32])
    }

    /// One playlist whose entries are on `maps`, each with the game variant
    /// named after its letter.
    fn file(entries: &[(u32, &str)]) -> HopperFile {
        let mut file = HopperFile::blank();
        file.set_hopper(
            0,
            &Hopper {
                hopper_type: 4,
                status: 1,
                record_count: entries.len() as u32,
                name: String::new(),
                ranges: [1, 8, 6],
                dwords: vec![0; 18],
            },
        )
        .unwrap();
        file.set_record_count(0, entries.len() as u32).unwrap();
        for (j, (map, name)) in entries.iter().enumerate() {
            let mut slot = file.slot(0, j).unwrap().to_vec();
            set_slot_entry(
                &mut slot,
                &Entry {
                    map_id: *map,
                    weight: 1,
                    map_name: String::new(),
                    variant: VariantRecord::stock(GameType::Slayer, name),
                },
            )
            .unwrap();
            file.set_slot(0, j, &slot).unwrap();
        }
        file
    }

    /// Variant 1 is of lockout, 2 of midship, 3 is unlisted; no other is
    /// published.
    fn published(map_id: &MapId) -> EntryVariant {
        let (name, base_map, available) = match map_id.0[0] {
            1 => ("Castle", "lockout", true),
            2 => ("Keep", "midship", true),
            3 => ("Draft", "lockout", false),
            _ => ("", "", false),
        };
        EntryVariant {
            map_id: *map_id,
            id: if name.is_empty() { String::new() } else { map_id.to_string() },
            name: name.into(),
            base_map: base_map.into(),
            available,
        }
    }

    fn patch(records: serde_json::Value) -> HoppersPatch {
        serde_json::from_value(json!({"hoppers": [{"index": 0, "records": records}]})).unwrap()
    }

    fn record(extra: serde_json::Value) -> serde_json::Value {
        let mut r = json!({"id": 50, "string": "", "flags": 0, "dwords": [1, 0]});
        r.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        r
    }

    #[test]
    fn a_reorder_carries_a_dropped_entry_drops_and_null_clears() {
        let before = Table::from([((0, 0), id(1)), ((0, 1), id(2)), ((1, 0), id(9))]);
        // Swapped, and a third copied out of another playlist.
        let after = patched(
            &before,
            &patch(json!([
                record(json!({"from": 1})),
                record(json!({"from": 0})),
                record(json!({"from": 0, "from_hopper": 1})),
            ])),
        );
        assert_eq!(
            after,
            Table::from([((0, 0), id(2)), ((0, 1), id(1)), ((0, 2), id(9)), ((1, 0), id(9))])
        );
        // In place, cleared, set, and built afresh.
        let after = patched(
            &before,
            &patch(json!([
                record(json!({})),
                record(json!({"map_variant": null})),
                record(json!({"from": 0, "map_variant": id(3)})),
                record(json!({"variant": "slayer/Team Slayer"})),
            ])),
        );
        assert_eq!(after, Table::from([((0, 0), id(1)), ((0, 2), id(3)), ((1, 0), id(9))]));
        // A title alone moves nothing, and a cleared playlist has none.
        let title: HoppersPatch =
            serde_json::from_value(json!({"hoppers": [{"index": 0, "title": "x"}]})).unwrap();
        assert_eq!(patched(&before, &title), before);
        let clear: HoppersPatch =
            serde_json::from_value(json!({"hoppers": [{"index": 0, "clear": true}]})).unwrap();
        assert_eq!(patched(&before, &clear), Table::from([((1, 0), id(9))]));
    }

    #[test]
    fn an_entry_takes_a_listed_variant_of_its_own_map() {
        let f = file(&[(50, "A"), (20, "A")]);
        let say = |rows: &[(usize, MapId)]| {
            let table: Table = rows.iter().map(|&(j, v)| ((0, j), v)).collect();
            check(&f, &[0], &table, published).map_err(|e| e.message)
        };
        assert_eq!(say(&[(0, id(1)), (1, id(2))]), Ok(()));
        assert_eq!(
            say(&[(1, id(1))]).unwrap_err(),
            "playlist 1 entry 2: Castle is a variant of lockout, and the entry's map is midship"
        );
        assert!(say(&[(0, id(7))]).unwrap_err().contains("is published here"));
        assert!(say(&[(0, id(3))]).unwrap_err().contains("Draft is not listed on Live"));
        assert!(say(&[(5, id(1))]).unwrap_err().contains("has no entry 6"));
    }

    #[test]
    fn like_entries_name_one_map_variant() {
        let f = file(&[(50, "A"), (50, "A"), (50, "B")]);
        let both = |a: Option<MapId>, b: Option<MapId>| {
            let table: Table = [((0, 0), a), ((0, 1), b)]
                .into_iter()
                .filter_map(|(at, v)| Some((at, v?)))
                .collect();
            check(&f, &[0], &table, published).map_err(|e| e.message)
        };
        assert_eq!(both(None, None), Ok(()));
        assert_eq!(both(Some(id(1)), Some(id(1))), Ok(()));
        let why = both(Some(id(1)), None).unwrap_err();
        assert!(why.contains("entries 1 and 2 have the same map and game variant"), "{why}");
        // Another game variant tells them apart.
        let table = Table::from([((0, 2), id(1))]);
        assert!(check(&f, &[0], &table, published).is_ok());
    }
}
