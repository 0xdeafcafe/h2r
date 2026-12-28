//! Lightmaps at a glance (docs/apps/studio/light-lens.md, "Lightmaps"): each
//! BSP of the map's lightmap on disk (its bundle, size, when it was baked),
//! whether a bake runs, the last one's
//! outcome, and the World's lighting views. The bundles are read from
//! `<data>/lightmaps/<map>-bsp<N>/<state hash>.h2lm` as the bake writes them
//! (`h2 lighting lightmaps`), so a bake the CLI ran or an earlier session ran
//! shows too. The bake itself is `app::light_bake`'s; this only reads.
//!
//! Only a level made in ick has Studio's bakes to show (`light_bake::gate`): any
//! other map answers `custom` false with the reason, no BSPs and no bake,
//! and keeps only the World's shading views.
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use scenario_edit::native_view::Lighting as Shading;
use serde_json::{Value, json};

use super::App;

/// One BSP's lightmap on disk.
#[derive(Clone, Debug, PartialEq)]
pub struct BspDisk {
    pub bsp: u16,
    /// The newest bundle: the one a world loads.
    pub bundle: PathBuf,
    /// The bundle's file stem: the state hash it was baked for.
    pub state: String,
    pub bytes: u64,
    /// When it was written, ms since the epoch.
    pub baked_ms: Option<u64>,
    /// Older bundles of other states in the folder.
    pub older: usize,
}

impl BspDisk {
    pub fn json(&self) -> Value {
        json!({
            "bsp": self.bsp,
            "baked": true,
            "bundle": self.bundle,
            "state": self.state,
            "bytes": self.bytes,
            "baked_ms": self.baked_ms,
            "older_bundles": self.older,
        })
    }
}

/// The BSP index of a folder named `<map>-bsp<N>`.
fn bsp_of(folder: &str, map: &str) -> Option<u16> {
    folder.strip_prefix(map)?.strip_prefix("-bsp")?.parse().ok()
}

/// `map`'s lightmaps under `data`, one per BSP that has a bundle, in BSP
/// order. Nothing is written; a missing folder reads as no bundle.
pub fn read_disk(data: &Path, map: &str) -> Vec<BspDisk> {
    let Ok(rd) = std::fs::read_dir(data.join("lightmaps")) else { return Vec::new() };
    let mut out: Vec<BspDisk> = rd
        .flatten()
        .filter_map(|e| {
            let bsp = bsp_of(e.file_name().to_str()?, map)?;
            let mut bundles: Vec<(u64, PathBuf, u64)> = std::fs::read_dir(e.path())
                .ok()?
                .flatten()
                .filter(|f| f.path().extension().is_some_and(|x| x == "h2lm"))
                .filter_map(|f| {
                    let meta = f.metadata().ok()?;
                    let ms = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64;
                    Some((ms, f.path(), meta.len()))
                })
                .collect();
            bundles.sort();
            let (ms, bundle, bytes) = bundles.pop()?;
            let state = bundle.file_stem()?.to_string_lossy().into_owned();
            Some(BspDisk { bsp, bundle, state, bytes, baked_ms: Some(ms), older: bundles.len() })
        })
        .collect();
    out.sort_by_key(|b| b.bsp);
    out
}

/// The shadings the World offers, id and label: the game's look, the debug
/// views and the collision view (`scenario_edit::native_view::Lighting`).
pub fn shadings() -> Vec<Value> {
    Shading::ALL.iter().map(|s| json!({"id": s.id(), "label": s.name(), "debug": s.is_debug()})).collect()
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// `map`'s lightmaps on disk, read again at most every 2 s.
    pub fn lightmaps_on_disk(&self, map: &str) -> Vec<BspDisk> {
        type Read = (Instant, PathBuf, String, Vec<BspDisk>);
        thread_local! {
            static DISK: RefCell<Option<Read>> = const { RefCell::new(None) };
        }
        let root = self.data_root();
        DISK.with(|held| {
            let mut held = held.borrow_mut();
            let fresh = held.as_ref().is_some_and(|(at, r, m, _)| *r == root && m == map && at.elapsed() < Duration::from_secs(2));
            if !fresh {
                let disk = read_disk(&root, map);
                *held = Some((Instant::now(), root, map.to_owned(), disk));
            }
            held.as_ref().map(|(.., disk)| disk.clone()).unwrap_or_default()
        })
    }

    /// Why the bakes on disk are out of date, in the window's words: a
    /// recipe save since the last bake, or edits to the level's geometry or
    /// lights the background bake has not baked yet (`bake_dirty`), or has
    /// baked only where a light falls (`light_bake_auto::Auto::rest`), or
    /// edits not saved yet that Play or the level view showed
    /// (`light_bake::play_copy`). `None` while they are current or Studio
    /// does not know.
    pub fn lightmaps_stale(&self) -> Option<&'static str> {
        if self.light_bake.rebake_needed {
            Some("Out of date: the recipe changed since")
        } else if self.light_bake.auto.dirty() {
            Some("Out of date: the level's geometry or lights changed since")
        } else if !self.light_bake.auto.rest.is_empty() {
            Some("Partly out of date: only the pages a changed light falls on were baked since")
        } else if self.light_shown_older() {
            Some("Out of date: the level's edits are newer. Save it, then bake")
        } else {
            None
        }
    }

    /// The World's shading views, as `lighting.lightmaps` answers them.
    fn lightmaps_view_json(&self) -> Value {
        json!({
            "shading": self.lighting.id(),
            "shadings": shadings(),
            "lighting": self.pairing.engine.lighting.map(|l| l.name()),
            "game_mode": self.pairing.engine.mode.as_deref().unwrap_or("lit"),
        })
    }

    /// The `lighting.lightmaps` answer for `map`: its BSPs' lightmaps on
    /// disk, the bake and the views. A map that is not custom answers its
    /// refusal and the views alone.
    pub fn lightmaps_json(&mut self, map: Option<&str>) -> Value {
        let map = self.light_bake_map(map);
        let data = self.data_root();
        let verdict = match &map {
            Some(m) => self.light_bake_verdict(m).map(|_| ()),
            None => Err("no map: open a level or name one".to_owned()),
        };
        if let Err(why) = verdict {
            return json!({
                "map": map, "custom": false, "refused": why, "folder": data.join("lightmaps"),
                "bsps": [], "baked": 0, "last_baked_ms": null, "rebake_needed": false, "stale": null,
                "confirm": null, "auto": null, "bake": null, "queue_running": self.light_bake.queue.active(),
                "view": self.lightmaps_view_json(),
            });
        }
        let disk = map.as_deref().map(|m| read_disk(&data, m)).unwrap_or_default();
        // The BSPs the last bake of this map met but left without a bundle
        // (`none`: the BSP has no lightmap, `failed`).
        let last = self.light_bake.last().cloned();
        let status = last.as_ref().and_then(|r| self.light_bake_status(r.job).ok().map(|s| (r.clone(), s)));
        let mut bsps: Vec<Value> = disk.iter().map(BspDisk::json).collect();
        if let (Some(m), Some((run, s))) = (&map, &status)
            && &run.ask.map == m
        {
            for b in s.bsps.iter().filter(|b| matches!(b.state.as_str(), "none" | "failed" | "running")) {
                if !disk.iter().any(|d| d.bsp == b.bsp) {
                    bsps.push(json!({"bsp": b.bsp, "baked": false, "state": b.state, "error": b.error}));
                }
            }
            bsps.sort_by_key(|v| v["bsp"].as_u64());
        }
        let bake = match &status {
            Some((run, s)) => json!({
                "job": run.job, "map": run.ask.map, "tier": run.ask.tier, "state": s.state, "running": !s.done,
                "percent": s.percent(&run.ask), "progress": if s.done { Value::Null } else { json!(s.progress()) },
                "seconds": (s.seconds * 10.0).round() / 10.0, "error": s.error, "applied": run.applied_ms.is_some(),
            }),
            None => Value::Null,
        };
        let queue = self.light_bake.queue.active();
        let auto = self.light_bake_auto_json(false, super::light_bake_auto::now_ms());
        let newest = disk.iter().filter_map(|b| b.baked_ms).max();
        json!({
            "map": map,
            "custom": true,
            "refused": null,
            "folder": data.join("lightmaps"),
            "bsps": bsps,
            "baked": disk.len(),
            "last_baked_ms": newest,
            "rebake_needed": self.light_bake.rebake_needed,
            "stale": self.lightmaps_stale(),
            "confirm": self.light_bake.confirm.as_ref().map(|a| a.question()),
            "auto": {"enabled": auto["enabled"], "phase": auto["phase"], "words": auto["words"]},
            "bake": bake,
            "queue_running": queue,
            "view": self.lightmaps_view_json(),
        })
    }
}

#[cfg(test)]
#[path = "lightmap_status_tests.rs"]
mod tests;
