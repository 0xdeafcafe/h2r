//! What the open level calls its recordings, which its scripts name
//! ([`Scenario::names_for_scripts`]). The recordings themselves are read and
//! edited by whoever makes the writes to them
//! ([`Scenario::set_recording_changes`]).
use content::level_doc::recordings::BLOCK;

use super::*;

/// The most recordings the block may claim: past it, it is taken as damaged.
const MOST: u32 = 0x1000;

/// The names of the recordings of the scenario `payload`, by their place;
/// `fetch` reads what it points at. A block that does not read has none, and
/// whoever reads the recordings says why.
pub(super) fn decode(payload: &[u8], fetch: &mut dyn FnMut(u32, u32) -> Result<Vec<u8>>) -> Vec<String> {
    let (at, stride) = (BLOCK.0 as usize, BLOCK.1);
    let (count, address) = (u32_at(payload, at), u32_at(payload, at + 4));
    if !(1..=MOST).contains(&count) {
        return Vec::new();
    }
    let rows = fetch(address, count * stride).unwrap_or_default();
    rows.chunks_exact(stride as usize).map(|row| crate::encounters::name32(row, 0)).collect()
}

impl Scenario {
    /// The names of the level's recordings, by their place: the map's own
    /// with [`Self::recordings_doc`] over them. A document of another map's
    /// recordings gives none, and does not open.
    pub(super) fn recording_names(&self) -> Vec<&str> {
        let own = self.recording_names.iter().map(String::as_str).collect();
        match &self.recording_doc {
            None => own,
            Some(doc) => doc.names(own).unwrap_or_default(),
        }
    }
}
