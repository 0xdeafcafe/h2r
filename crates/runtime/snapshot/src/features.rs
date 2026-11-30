//! The `features` section: each feature's own bytes by feature ID, as the
//! feature plan collects them (`feature::Plan::save_sections`, read back by
//! `load_sections`). This crate only stores them.
use crate::Error;
use crate::codec::{Reader, Writer};
use crate::container::{Codec, Snapshot, SnapshotWriter, Tag};

pub const FEATURES: Tag = Tag::new("features");
const VERSION: u32 = 1;

pub fn save_features(out: &mut SnapshotWriter, sections: &[(&str, Vec<u8>)]) -> Result<(), Error> {
    let mut w = Writer::new();
    w.list(sections, |w, (id, bytes)| {
        w.str(id).blob(bytes);
    });
    out.section(FEATURES, VERSION, Codec::Zstd, w.into_bytes())?;
    Ok(())
}

/// The `allocs` section: the game plan's guest allocation table, so the sim
/// rig builds its plan with every feature's allocations at the recorded
/// addresses (docs/apps/boot/sim-rig.md).
pub const ALLOCS: Tag = Tag::new("allocs");
const ALLOCS_VERSION: u32 = 1;

/// One allocation of the saved game's plan: `ordinal` counts the feature's
/// allocations of the same `presentation_only` end, in the order it asked
/// for them. `perms` is `runtime::guest::Permissions::bits`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllocRecord {
    pub feature: String,
    pub presentation_only: bool,
    pub ordinal: u32,
    pub addr: u32,
    pub len: u32,
    pub perms: u8,
}

pub fn save_allocs(out: &mut SnapshotWriter, allocs: &[AllocRecord]) -> Result<(), Error> {
    let mut w = Writer::new();
    w.list(allocs, |w, a| {
        w.str(&a.feature).bool(a.presentation_only).u32(a.ordinal).u32(a.addr).u32(a.len).u8(a.perms);
    });
    out.section(ALLOCS, ALLOCS_VERSION, Codec::Zstd, w.into_bytes())?;
    Ok(())
}

/// The recorded allocation table, or `None` for a snapshot saved before
/// it was recorded.
pub fn load_allocs(snapshot: &Snapshot<'_>) -> Result<Option<Vec<AllocRecord>>, Error> {
    if snapshot.section(ALLOCS)?.is_none() {
        return Ok(None);
    }
    let bytes = snapshot.require(ALLOCS, ALLOCS_VERSION..=ALLOCS_VERSION)?;
    let mut r = Reader::new(&bytes, "allocs");
    let out = r.list(17, |r| {
        Ok(AllocRecord {
            feature: r.str()?.to_owned(),
            presentation_only: r.bool()?,
            ordinal: r.u32()?,
            addr: r.u32()?,
            len: r.u32()?,
            perms: r.u8()?,
        })
    })?;
    r.finish()?;
    Ok(Some(out))
}

pub fn load_features(snapshot: &Snapshot<'_>) -> Result<Vec<(String, Vec<u8>)>, Error> {
    let bytes = snapshot.require(FEATURES, VERSION..=VERSION)?;
    let mut r = Reader::new(&bytes, "features");
    let out = r.list(8, |r| Ok((r.str()?.to_owned(), r.blob()?.to_vec())))?;
    r.finish()?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BuildKey, Header};

    #[test]
    fn feature_sections_round_trip_in_order() {
        let build = BuildKey {
            stamp: "s".into(),
            switches: String::new(),
        };
        let mut w = SnapshotWriter::new(Header {
            build: build.clone(),
            name: "f".into(),
            tick: 0,
            presents: 0,
            notes: Vec::new(),
        });
        let allocs = vec![AllocRecord {
            feature: "a".into(),
            presentation_only: true,
            ordinal: 3,
            addr: 0xa0c8_1000,
            len: 0x20,
            perms: 3,
        }];
        save_allocs(&mut w, &allocs).unwrap();
        save_features(
            &mut w,
            &[("lockstep", vec![1; 16]), ("h1-health", Vec::new())],
        )
        .unwrap();
        let file = w.finish().unwrap();
        let snapshot = Snapshot::open(&file, &build).unwrap();
        assert_eq!(load_allocs(&snapshot).unwrap(), Some(allocs));
        assert_eq!(
            load_features(&snapshot).unwrap(),
            vec![
                ("lockstep".to_string(), vec![1; 16]),
                ("h1-health".to_string(), Vec::new())
            ]
        );
    }
}
