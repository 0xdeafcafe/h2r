//! What is built from the player's own disc stays on this machine
//! (docs/apps/studio/structure-pack.md, "Built from your disc"): the open
//! map and the map in front are looked at before an export writes them or
//! the live link sends them to a game on another machine.
use std::io::{Read, Seek, SeekFrom};
use std::net::IpAddr;
use std::sync::Mutex;

use agent_proto::Endpoint;
use content::disc_mark::{self, Refused, Way};

use super::App;

/// Whether the open map was marked when last read, by the map's revision.
#[derive(Default)]
pub struct OpenMap(Mutex<Option<(u64, bool)>>);

impl App {
    /// Whether the open map holds something built from the disc. The map is
    /// read once for each open.
    fn open_map_marked(&self) -> Result<bool, String> {
        let Some(source) = self.session.source() else {
            return Ok(false);
        };
        let rev = self.session.world_rev();
        let mut last = self
            .open_map_mark
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some((at, found)) = *last
            && at == rev
        {
            return Ok(found);
        }
        let found = source
            .reader_region()
            .and_then(|(from, at, len)| Ok(marked(from, at, len)?))
            .map_err(|e| format!("can't tell whether the open map was built from a disc: {e}"))?;
        *last = Some((rev, found));
        Ok(found)
    }

    /// Why the open map may not go `way`.
    pub(crate) fn open_map_stays(&self, way: Way) -> Option<String> {
        stays(self.loaded_map(), self.open_map_marked(), way)
    }

    /// Why the map in front, the browsed one or the open one, may not go
    /// `way`.
    pub(crate) fn shown_map_stays(&self, way: Way) -> Option<String> {
        if self.browsing().is_none() {
            return self.open_map_stays(way);
        }
        let found = self.shown_reader().and_then(|(mut from, region, name)| {
            let (at, len) = region.unwrap_or((0, u64::MAX));
            marked(&mut from, at, len).map_err(|e| format!("{name}: {e}"))
        });
        stays(self.shown_map_name(), found, way)
    }
}

fn marked(mut from: impl Read + Seek, at: u64, len: u64) -> std::io::Result<bool> {
    from.seek(SeekFrom::Start(at))?;
    disc_mark::read_holds(from.take(len))
}

/// A map that can't be read is not taken for an unmarked one.
fn stays(name: Option<&str>, found: Result<bool, String>, way: Way) -> Option<String> {
    match found {
        Ok(true) if !way.allowed() => {
            let name = name.unwrap_or("The map").to_owned();
            Some(Refused { name, way }.to_string())
        }
        Ok(_) => None,
        Err(why) => Some(why),
    }
}

/// Whether the game at `endpoint` is on a machine that is not known to be
/// the player's own. `consoles` are the addresses Studio is set up to send
/// builds to.
pub(crate) fn on_another_machine(endpoint: &Endpoint, consoles: &[String]) -> bool {
    match endpoint {
        Endpoint::Unix(_) => false,
        Endpoint::Lab { .. } => true,
        Endpoint::Tcp(address) => {
            let host = address
                .rsplit_once(':')
                .map_or(address.as_str(), |(host, _)| host);
            let host = host.trim_start_matches('[').trim_end_matches(']');
            let here = host.eq_ignore_ascii_case("localhost")
                || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
            !here && !consoles.iter().any(|own| own.eq_ignore_ascii_case(host))
        }
    }
}

/// The consoles Studio is set up to send builds to.
pub(crate) fn own_consoles() -> Vec<String> {
    let configured = std::env::var("H2_XBOX").ok();
    crate::device_discovery::xbox_consoles(configured.as_deref())
        .into_iter()
        .map(|device| device.id)
        .collect()
}

#[cfg(test)]
#[path = "disc_mark_tests.rs"]
pub(crate) mod tests;
