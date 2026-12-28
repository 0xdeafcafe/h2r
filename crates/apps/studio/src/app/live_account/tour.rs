//! Read-only, in-memory Live playlist baseline for an isolated tour.

use super::{LiveAccount, LiveClient, LocalEntry, Served, Uploaded};
use std::sync::Arc;

const SERVER: &str = "studio-tour.invalid";

pub(super) fn baseline() -> Result<Served, String> {
    let mut lineup = hopper_edit::HopperSession::new();
    lineup.new_default_set();
    let (bytes, table) = lineup.to_serve().map_err(|why| why.to_string())?;
    Ok(Served { bytes, table })
}

struct PlaylistBaseline(Served);

impl LiveClient for PlaylistBaseline {
    fn sign_in(&self, _: &str, _: &str, _: &str) -> Result<LocalEntry, String> {
        Err("The playlist stand-in has no sign-in service".into())
    }

    fn is_admin(&self, _: &LocalEntry) -> Result<bool, String> {
        Ok(true)
    }

    fn upload(&self, _: &LocalEntry, _: &str, _: Option<&[u8]>) -> Result<Uploaded, String> {
        Err("The playlist stand-in is read-only".into())
    }

    fn playlists(&self, _: &LocalEntry) -> Result<Served, String> {
        Ok(self.0.clone())
    }
}

impl LiveAccount {
    pub(crate) fn tour_playlists_ready(&self) -> bool {
        self.preview_playlists && self.entry.as_ref().is_some_and(|entry| entry.server_id == SERVER)
    }

    pub(crate) fn tour_playlists(&mut self, on: bool) -> Result<(), String> {
        if !self.preview_playlists {
            return Err("The playlist stand-in takes an isolated session".into());
        }
        let mut live = Self::isolated();
        if on {
            live.client = Arc::new(PlaylistBaseline(baseline()?));
            let entry = LocalEntry {
                xuid: live_proto::Xuid(0x9000_0000_0000_0001),
                gamertag: "Tour stand-in".into(),
                id: format!("acct:9000000000000001@{SERVER}"),
                server: format!("https://{SERVER}"),
                server_id: SERVER.into(),
                key: Arc::new(live_proto::sign::KeyPair::generate()),
            };
            live.keep(entry, true)?;
        }
        *self = live;
        Ok(())
    }
}
