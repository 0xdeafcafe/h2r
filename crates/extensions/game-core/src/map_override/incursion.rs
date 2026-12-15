//! One private multiplayer round on an otherwise ordinary menu boot.
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use crate::{campaign_cache, map_slots};
use runtime::Guest;

const SLOT: &str = "coagulation";
const SOURCE: &str = r"d:\maps\coagulation.map";
const MAP: &str = "incursion";

#[derive(Clone)]
pub struct IncursionMount {
    dvd: Arc<Mutex<vfs::Vfs>>,
    binding: vfs::MapRebind,
    path: PathBuf,
}

pub struct PreparedIncursion {
    dvd: Arc<Mutex<vfs::Vfs>>,
    file: vfs::PreparedMapRebind,
}

pub struct IncursionLease {
    dvd: Arc<Mutex<vfs::Vfs>>,
    file: vfs::MapLease,
    checksum: u32,
    prior: map_slots::RetiredReloadKeys,
}

impl IncursionMount {
    pub fn new(dvd: Arc<Mutex<vfs::Vfs>>, binding: vfs::MapRebind, data_root: &Path) -> Self {
        Self {
            dvd,
            binding,
            path: data_root.join("incursion-native-map/coagulation.map"),
        }
    }

    /// Worker only. Pin the exact bytes that passed CLI campaign-kit validation.
    pub fn prepare(&self) -> Result<PreparedIncursion, String> {
        let path = self
            .path
            .canonicalize()
            .map_err(|e| format!("Incursion map: {e}"))?;
        let stamp = std::fs::read_to_string(self.path.with_extension("stamp"))
            .map_err(|e| format!("Incursion map receipt: {e}"))?;
        let file = self.binding.prepare_round(
            SLOT,
            MAP,
            &path,
            map::writer::NATIVE_STORE_MULTIPLAYER_FILE_LIMIT,
        )?;
        let hash = file.sha256();
        if !stamp
            .trim_end()
            .split_once(' ')
            .is_some_and(|(key, digest)| {
                key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()) && digest == hash
            })
        {
            return Err("Incursion map differs from its verified kit receipt".into());
        }
        self.binding
            .attach(&mut self.dvd.lock().unwrap_or_else(|e| e.into_inner()))?;
        Ok(PreparedIncursion {
            dvd: self.dvd.clone(),
            file,
        })
    }
}

impl PreparedIncursion {
    /// Game tick immediately before the options queue. Never reopen the source
    /// path here, since the CLI may already have replaced it for another boot.
    pub fn arm(self, guest: &mut Guest) -> Result<IncursionLease, String> {
        let capacity = campaign_cache::multiplayer_capacity(guest)?;
        let checksum = self.file.checksum();
        let mut prior = map_slots::round_keys(guest, SOURCE)?;
        let dvd = self.dvd.lock().unwrap_or_else(|e| e.into_inner());
        let file = match prior
            .retire(guest)
            .and_then(|()| self.file.lease(&dvd, capacity))
        {
            Ok(file) => file,
            Err(error) => {
                prior.restore(guest).map_err(|e| format!("{error}. {e}"))?;
                return Err(error);
            }
        };
        drop(dvd);
        Ok(IncursionLease {
            dvd: self.dvd,
            file,
            checksum,
            prior,
        })
    }
}

impl IncursionLease {
    /// Verify the actual resident multiplayer copy before admitting the Director.
    pub fn verify(&self, guest: &Guest) -> Result<(), String> {
        let header = map_slots::RECORDS + 3 * map_slots::STRIDE + map_slots::HEADER;
        if guest.u32(map_slots::CURRENT).ok() != Some(3)
            || !map_slots::current_source(guest).is_some_and(|p| p.eq_ignore_ascii_case(SOURCE))
            || guest.u32(header + 0x2d0).ok() != Some(self.checksum)
            || !crate::telemetry::loaded_map_name(guest)
                .ok()
                .is_some_and(|n| n.eq_ignore_ascii_case(MAP))
        {
            return Err(
                "the loaded multiplayer slot does not match the prepared Incursion map".into(),
            );
        }
        Ok(())
    }

    /// Only for a rejected queue, before the copier can replace any payload.
    pub fn rollback(&mut self, guest: &mut Guest) -> Result<(), String> {
        map_slots::round_keys(guest, SOURCE)?;
        let dvd = self.dvd.lock().unwrap_or_else(|e| e.into_inner());
        self.file.release(&dvd)?;
        self.prior.restore(guest)
    }

    /// After an accepted queue the old slot contents may have been overwritten.
    /// Force a fresh stock copy even when the private game failed during loading.
    pub fn release(&mut self, guest: &mut Guest) -> Result<(), String> {
        let mut keys = map_slots::round_keys(guest, SOURCE)?;
        let dvd = self.dvd.lock().unwrap_or_else(|e| e.into_inner());
        keys.retire(guest)?;
        self.file.release(&dvd)
    }
}
