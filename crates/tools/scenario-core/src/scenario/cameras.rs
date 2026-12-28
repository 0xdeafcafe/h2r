//! The open level's cutscene camera points
//! (docs/tools/scenario-edit/level-document.md, "The camera points"): the
//! scenario's block at `+0x1e8`, which a level document says the moved points
//! of. The writes to it are [`Scenario::set_cinematic_changes`]'.
use content::level_doc::CamerasDoc;
use content::level_doc::cameras::{PLACE, POINTS};

use super::*;

/// The most points the block may claim: past it, it is taken as damaged.
const MOST: u32 = 0x1000;

/// The points as the map has them.
#[derive(Clone, Debug, Default)]
pub(super) struct Cameras {
    address: u32,
    rows: Vec<Vec<u8>>,
    /// Why the block does not read, when it does not.
    error: Option<String>,
}

impl Cameras {
    /// Read the block of the scenario `payload`; `fetch` reads what it
    /// points at.
    pub(super) fn decode(payload: &[u8], fetch: &mut dyn FnMut(u32, u32) -> Result<Vec<u8>>) -> Self {
        let (at, stride) = (POINTS.0 as usize, POINTS.1);
        let (count, address) = (u32_at(payload, at), u32_at(payload, at + 4));
        let read = match count {
            0 => return Self::default(),
            1..=MOST => fetch(address, count * stride),
            _ => Err(Error::Invalid("the scenario claims more camera points than a map holds")),
        };
        match read {
            Ok(bytes) => Self {
                address,
                rows: bytes.chunks_exact(stride as usize).map(<[u8]>::to_vec).collect(),
                error: None,
            },
            Err(e) => Self { error: Some(e.to_string()), ..Self::default() },
        }
    }

    /// The points with `patches` over them. An error is a patch of another
    /// thing than where a point is.
    fn with(&self, patches: &[(u32, Vec<u8>)]) -> std::result::Result<Vec<Vec<u8>>, String> {
        let stride = POINTS.1 as usize;
        let mut rows = self.rows.clone();
        for (address, bytes) in patches {
            let at = address.checked_sub(self.address).map(|at| at as usize);
            let place = at.and_then(|at| {
                let to = at % stride..at % stride + bytes.len();
                (to.start >= PLACE).then_some(())?;
                rows.get_mut(at / stride)?.get_mut(to)
            });
            place
                .ok_or_else(|| format!("the cutscene change at {address:#x} is not of a camera point"))?
                .copy_from_slice(bytes);
        }
        Ok(rows)
    }
}

impl Scenario {
    /// The original camera points in map order, before document edits.
    pub fn camera_poses(&self) -> impl Iterator<Item = ([f32; 3], [f32; 3])> + '_ {
        self.cameras.rows.iter().map(|row| {
            let triple = |at: usize| std::array::from_fn(|i| f32_at(row, at + i * 4));
            (triple(PLACE), triple(PLACE + 12))
        })
    }

    /// The moved camera points as a level document says them; an error is a
    /// cutscene change no document holds.
    pub fn cameras_doc(&self) -> std::result::Result<Option<CamerasDoc>, String> {
        CamerasDoc::of(&self.cameras.rows, &self.cameras.with(&self.cinematic_patches)?)
    }

    /// The position and orientation (yaw, pitch and roll) of the level's
    /// camera point `at`, when it is not where the map has it.
    pub fn moved_camera(&self, at: usize) -> Option<([f32; 3], [f32; 3])> {
        let now = self.cameras.with(&self.cinematic_patches).ok()?.into_iter().nth(at)?;
        let place = |from: usize| std::array::from_fn(|i| f32_at(&now, from + i * 4));
        (self.cameras.rows[at] != now).then(|| (place(PLACE), place(PLACE + 12)))
    }

    /// The writes that move the map's own points as `doc` says: each one's
    /// position and orientation.
    pub(super) fn camera_patches(&self, doc: &CamerasDoc) -> std::result::Result<Vec<(u32, Vec<u8>)>, String> {
        let was = &self.cameras.rows;
        if let Some(why) = &self.cameras.error {
            return Err(format!("the cutscene camera points do not read: {why}"));
        }
        doc.check_source(was)?;
        let now = doc.apply(was)?;
        let rows = was.iter().zip(&now).enumerate();
        Ok(rows
            .filter(|(_, (was, now))| was != now)
            .map(|(i, (_, now))| {
                let at = self.cameras.address + i as u32 * POINTS.1 + PLACE as u32;
                (at, now[PLACE..].to_vec())
            })
            .collect())
    }
}
